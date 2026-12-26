//! `talaria workflow join`: show how a finished run's work would be joined. That only reads: no
//! branch, folder or file is changed. With `--check` or `--no-check` it joins the work.
use std::{
    collections::BTreeSet,
    io::{self, Write},
    path::{Path, PathBuf},
};

use clap::Args;
use serde::Serialize;
use talaria_workflow::{
    join::{
        Commit, FolderContents, JoinAgent, JoinError, JoinPlan, Purpose, SavedBecause,
        agent_names as raw_names, incomplete_ending, plan, saved_note,
    },
    runner::{self, CallEnding, FindError, RunStatus},
};

use crate::{
    args::{required_path, required_text},
    fleet_cmd::escape_line,
    workflow::safe,
};

mod run;

/// Show how to join the work of a finished run: the commits its agents left, in the order the
/// agents finished, and what each agent's folder still holds. That changes nothing.
///
/// With --check or --no-check, join the commits listed under "To join" into one new branch. It is
/// never pushed or merged, and your checkout and your branches stay as they are.
#[derive(Clone, Debug, Args)]
pub struct JoinArgs {
    /// The finished run whose work to look at.
    #[arg(value_name = "RUN", value_parser = required_text)]
    pub target: String,
    /// Print one JSON object instead of text.
    #[arg(long)]
    pub json: bool,
    /// Use this runs directory instead of the configured one.
    #[arg(long, value_parser = required_path)]
    pub runs_dir: Option<PathBuf>,
    /// Join, and create the branch only when this shell command succeeds on the result. It runs
    /// code the agents wrote.
    #[arg(long, value_name = "COMMAND", value_parser = required_text, group = "joining")]
    #[arg(conflicts_with = "json", help_heading = "Joining")]
    pub check: Option<String>,
    /// Join without a check.
    #[arg(
        long,
        group = "joining",
        conflicts_with = "json",
        help_heading = "Joining"
    )]
    pub no_check: bool,
    /// When the check fails, look for the work that makes it fail, set that aside and join the
    /// rest. This runs the check many more times. After a join whose check failed, it goes on
    /// from there.
    #[arg(long, requires = "check", help_heading = "Joining")]
    pub find_failing: bool,
    /// Join the saved work of this agent as well: its commits if it did not complete, and its
    /// uncommitted changes. Can be given more than once.
    #[arg(long, value_name = "AGENT", value_parser = required_text)]
    #[arg(requires = "joining", help_heading = "Joining")]
    pub include: Vec<String>,
    /// Leave the work of this agent out. Can be given more than once.
    #[arg(long, value_name = "AGENT", value_parser = required_text)]
    #[arg(requires = "joining", help_heading = "Joining")]
    pub skip: Vec<String>,
    /// The commit the branch starts from. Needed when the agents started from different ones.
    #[arg(long, value_name = "COMMIT", value_parser = required_text)]
    #[arg(requires = "joining", help_heading = "Joining")]
    pub base: Option<String>,
    /// Join although the plan is incomplete, so that work may be missing from the branch.
    #[arg(long, requires = "joining", help_heading = "Joining")]
    pub accept_incomplete: bool,
    /// Start without asking.
    #[arg(long, short, requires = "joining", help_heading = "Joining")]
    pub yes: bool,
}

const FORMAT: &str = "talaria.workflow-join-plan.v1";
/// How many names one line of text shows; `--json` has them all.
const NAMES_SHOWN: usize = 5;
/// The widest column of agent names in the text. A longer name moves only its own line.
const NAME_WIDTH: usize = 40;

#[derive(Serialize)]
struct Document<'a> {
    format: &'static str,
    #[serde(flatten)]
    plan: &'a JoinPlan,
}

/// Write to standard error. There may be nobody left to read it, which must not change how the
/// command ends.
fn tell(text: &str) {
    let _ = io::stderr().write_all(text.as_bytes());
}

fn fail(text: impl std::fmt::Display, code: u8) -> u8 {
    tell(&format!("{}\n", safe(&text.to_string())));
    code
}

pub async fn execute(args: JoinArgs) -> u8 {
    let runs = runner::runs_dir(args.runs_dir.as_deref());
    let dir = match runner::find_run(&runs, &args.target) {
        Ok(dir) => dir,
        Err(e @ (FindError::UnknownId { .. } | FindError::NotAFolder { .. })) => return fail(e, 2),
        Err(e) => return fail(e, 1),
    };
    let run_id = dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let plan = match plan(&dir) {
        Ok(plan) => plan,
        Err(error) => return fail(refusal(&run_id, &error), refusal_code(&error)),
    };
    if args.no_check || args.check.is_some() {
        return run::execute(&args, &dir, &plan).await;
    }
    let body = if args.json {
        match serde_json::to_string(&Document {
            format: FORMAT,
            plan: &plan,
        }) {
            Ok(body) => format!("{}\n", escape_line(&body)),
            Err(e) => return fail(e, 1),
        }
    } else {
        plan_text(&plan)
    };
    match io::stdout().write_all(body.as_bytes()) {
        // Work can be missing from a plan that is not complete, which is not a success.
        Ok(()) => u8::from(!plan.complete),
        Err(e) => fail(e, 1),
    }
}

/// Why nobody else can work on the run in `dir` now, when that is a join of it.
pub(crate) fn at_work(dir: &Path) -> Option<String> {
    let run = dir.file_name().unwrap_or_default().to_string_lossy();
    talaria_workflow::join::at_work(dir).then(|| {
        format!("a join of run {run} is at work; wait until it is done, or stop it where it runs")
    })
}

fn refusal_code(error: &JoinError) -> u8 {
    if matches!(error, JoinError::Unreadable(_)) {
        1
    } else {
        2
    }
}

/// What a run that nobody works on waits for, and how to go on.
pub(crate) fn parked(run_id: &str) -> String {
    format!(
        "is parked: it waits for your answer, and its agents may still be working at Hermes. talaria workflow resume {run_id} asks again and says how to answer; the answer abort ends the run"
    )
}

fn refusal(run_id: &str, error: &JoinError) -> String {
    let why = match error {
        JoinError::Running => {
            "is still running, or another command such as a join is working on it".to_owned()
        }
        JoinError::NotFinished(RunStatus::Interrupted) => {
            "was interrupted and its agents may still be working at Hermes; resume or stop it first"
                .to_owned()
        }
        JoinError::NotFinished(_) => parked(run_id),
        JoinError::Unreadable(reason) => return format!("run {run_id}: {reason}"),
    };
    format!("run {run_id} {why}. Only a finished run can be joined.")
}

fn plural(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

/// `names`, cut to what one line shows.
fn names<'a>(names: impl ExactSizeIterator<Item = &'a str>) -> String {
    let more = names.len().saturating_sub(NAMES_SHOWN);
    let mut shown: Vec<String> = names.take(NAMES_SHOWN).map(safe).collect();
    if more > 0 {
        shown.push(format!("{more} more"));
    }
    shown.join(", ")
}

/// The names of the plan's agents, as the terminal may show them.
fn agent_names(plan: &JoinPlan) -> Vec<String> {
    raw_names(plan).iter().map(|name| safe(name)).collect()
}

/// One row or more for `commits` of an agent: who they go by, with `why` behind the name, and
/// the commits. Those another agent made that did not complete, and those whose maker no log
/// shows, have rows of their own.
fn rows<'a>(
    plan: &JoinPlan,
    names: &[String],
    agent: &JoinAgent,
    why: &[&str],
    commits: &'a [Commit],
) -> Vec<(String, &'a [Commit])> {
    let name_of = |call: &str| {
        let mut agents = plan.agents.iter().zip(names);
        agents.find_map(|(agent, name)| (agent.call == call).then_some(name.as_str()))
    };
    let maker = |commit: &Commit| -> Option<String> {
        if agent.maker_unknown.contains(&commit.id) {
            return Some("maker unknown".into());
        }
        let mut from = agent.from_incomplete_agents.iter();
        let from = from.find(|from| from.commit == commit.id)?;
        let maker = name_of(&from.call).unwrap_or(&from.call);
        Some(format!(
            "made by {maker}, {}",
            incomplete_ending(from.ending)
        ))
    };
    let name = name_of(&agent.call).unwrap_or(&agent.call);
    commits
        .chunk_by(|one, next| maker(one) == maker(next))
        .map(|part| {
            let maker = part.first().and_then(maker);
            let why: Vec<&str> = why.iter().copied().chain(maker.as_deref()).collect();
            let who = if why.is_empty() {
                format!("{name}:")
            } else {
                format!("{name} ({}):", why.join(", "))
            };
            (who, part)
        })
        .collect()
}

/// The rows of each source the plan puts to `purpose`.
fn sources<'a>(
    plan: &'a JoinPlan,
    names: &[String],
    purpose: Purpose,
) -> Vec<(String, &'a [Commit])> {
    let mut all = Vec::new();
    for agent in &plan.agents {
        for source in agent.sources.iter().filter(|s| s.purpose == purpose) {
            let why = source
                .saved_because
                .map(|because| saved_note(agent, because));
            let place = source.branch.is_none().then_some("on no branch");
            let why: Vec<&str> = why.into_iter().chain(place).collect();
            all.extend(rows(plan, names, agent, &why, &source.commits));
        }
    }
    all
}

/// One line per commit: who made it, its id and its subject. A row shows up to `limit` commits
/// and counts the rest.
fn commit_lines(rows: &[(String, &[Commit])], limit: usize) -> String {
    let width = rows
        .iter()
        .filter(|(_, commits)| !commits.is_empty())
        .map(|(who, _)| who.chars().count())
        .filter(|width| *width <= NAME_WIDTH)
        .max()
        .unwrap_or(0);
    let mut text = String::new();
    for (who, commits) in rows {
        for commit in commits.iter().take(limit) {
            text.push_str(&format!(
                "  {who:width$} {} {}\n",
                short(&commit.id),
                safe(&commit.subject)
            ));
        }
        if commits.len() > limit {
            let more = commits.len() - limit;
            text.push_str(&format!("  {who:width$} {more} more, which --json names\n"));
        }
    }
    text
}

/// What an agent's folder holds that no commit has, or `None` when it holds no such thing.
fn folder_note(folder: &FolderContents) -> Option<String> {
    let group = |entries: &[String], one: &str, many: &str| {
        (!entries.is_empty()).then(|| {
            format!(
                "{} {} ({})",
                entries.len(),
                if entries.len() == 1 { one } else { many },
                names(entries.iter().map(String::as_str))
            )
        })
    };
    let parts: Vec<String> = [
        group(
            &folder.changed,
            "changed file not committed",
            "changed files not committed",
        ),
        group(
            &folder.untracked,
            "new file or folder not committed",
            "new files or folders not committed",
        ),
        group(
            &folder.ignored,
            "file or folder Git ignores",
            "files or folders Git ignores",
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

fn folder_lines(plan: &JoinPlan, names_of: &[String]) -> String {
    let mut text = String::new();
    let (mut clean, mut built, mut kinds) = (0, 0, BTreeSet::new());
    let mut gone: Vec<&str> = Vec::new();
    for (agent, name) in plan.agents.iter().zip(names_of) {
        let folder = &agent.folder;
        if !folder.exists {
            gone.push(name);
        } else if let Some(note) = folder_note(folder) {
            text.push_str(&format!("  {name}: {note}\n"));
        } else if agent.problem.is_some() {
            // The problem is named below; an empty list here proves nothing.
        } else if folder.build_output.is_empty() {
            clean += 1;
        } else {
            built += 1;
            kinds.extend(folder.build_output.iter().map(|path| {
                let path = path.trim_end_matches('/');
                format!("{}/", path.rsplit('/').next().unwrap_or(path))
            }));
        }
    }
    if built > 0 {
        text.push_str(&format!(
            "  {built} {} only build output ({})\n",
            if built == 1 { "holds" } else { "hold" },
            names(kinds.iter().map(String::as_str))
        ));
    }
    if clean > 0 {
        text.push_str(&format!(
            "  {clean} {} nothing uncommitted\n",
            if clean == 1 { "holds" } else { "hold" }
        ));
    }
    if !gone.is_empty() {
        text.push_str(&format!(
            "  {} gone: {}\n",
            gone.len(),
            names(gone.iter().copied())
        ));
    }
    text
}

/// The run, how many commits are to be joined, and where they start.
fn headline(plan: &JoinPlan) -> String {
    let with_work = plan
        .agents
        .iter()
        .filter(|agent| {
            agent
                .sources
                .iter()
                .any(|s| s.purpose == Purpose::Join && !s.commits.is_empty())
        })
        .count();
    let starts = match plan.starting_commits.as_slice() {
        [one] => short(one).to_owned(),
        many => format!(
            "{} different commits ({})",
            many.len(),
            names(many.iter().map(|commit| short(commit)))
        ),
    };
    format!(
        "Run {} ({}): {}\n",
        safe(&plan.run_id),
        plan.run_status.label(),
        if plan.commits.to_join == 0 {
            "nothing to join.".to_owned()
        } else {
            format!(
                "{} from {} to join, starting from {starts}.",
                plural(plan.commits.to_join, "commit"),
                plural(with_work, "agent"),
            )
        }
    )
}

/// What of the plan could not be read, one line for each agent.
fn problems(plan: &JoinPlan) -> Vec<String> {
    let agents = plan.agents.iter().zip(agent_names(plan));
    agents
        .filter_map(|(agent, name)| Some(format!("{name}: {}", safe(agent.problem.as_deref()?))))
        .collect()
}

fn plan_text(plan: &JoinPlan) -> String {
    let names_of = agent_names(plan);
    let mut text = headline(plan);
    let to_join = commit_lines(&sources(plan, &names_of, Purpose::Join), usize::MAX);
    if !to_join.is_empty() {
        text.push_str("\nTo join, in the order the agents finished:\n");
        text.push_str(&to_join);
    }
    let saved = commit_lines(&sources(plan, &names_of, Purpose::Saved), usize::MAX);
    if !saved.is_empty() {
        text.push_str("\nSaved, not joined:\n");
        text.push_str(&saved);
    }
    let on_no_branch: Vec<(String, &[Commit])> = plan
        .agents
        .iter()
        .flat_map(|agent| {
            let ended = (agent.ending != Some(CallEnding::Completed))
                .then(|| saved_note(agent, SavedBecause::AgentDidNotComplete));
            rows(
                plan,
                &names_of,
                agent,
                ended.as_slice(),
                &agent.on_no_branch,
            )
        })
        .collect();
    let on_no_branch = commit_lines(&on_no_branch, NAMES_SHOWN);
    if !on_no_branch.is_empty() {
        text.push_str("\nOn no branch, not joined:\n");
        text.push_str(&on_no_branch);
        text.push_str("  These are usually older versions of the commits above, left by an amend, a rebase or a reset. Talaria does not check that, so look at any you do not recognise.\n");
    }
    let mut started_from = String::new();
    for (agent, name) in plan.agents.iter().zip(&names_of) {
        for held in agent.sources.iter().flat_map(|s| &s.in_starting_commits) {
            started_from.push_str(&format!(
                "  {name}: {}, in {}\n",
                plural(held.commits, "commit"),
                short(&held.starting_commit)
            ));
        }
    }
    if !started_from.is_empty() {
        text.push_str("\nAlready in a commit that another agent started from:\n");
        text.push_str(&started_from);
    }
    let without: Vec<&str> = plan
        .agents
        .iter()
        .zip(&names_of)
        .filter(|(agent, _)| {
            agent.ending == Some(CallEnding::Completed)
                && agent.problem.is_none()
                && agent.on_no_branch.is_empty()
                && agent
                    .sources
                    .iter()
                    .all(|s| s.commits.is_empty() && s.in_starting_commits.is_empty())
        })
        .map(|(_, name)| name.as_str())
        .collect();
    if !without.is_empty() {
        text.push_str(&format!(
            "\nNo commits of their own to join: {}\n",
            names(without.into_iter())
        ));
    }
    let folders = folder_lines(plan, &names_of);
    if !folders.is_empty() {
        text.push_str("\nAgent folders:\n");
        text.push_str(&folders);
    }
    if !plan.notes.is_empty() {
        text.push_str("\nNotes:\n");
        for note in &plan.notes {
            text.push_str(&format!("  {}\n", safe(note)));
        }
    }
    text.push('\n');
    if !plan.complete {
        let problems = problems(plan);
        text.push_str("This plan is incomplete: some of the run's work could not be read.");
        text.push_str(if problems.is_empty() {
            " The notes say which.\n"
        } else {
            "\n"
        });
        for problem in problems {
            text.push_str(&format!("  {problem}\n"));
        }
    }
    text.push_str("This is a plan. Nothing was changed.\n");
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use talaria_workflow::join::{Began, CommitCounts, Source};

    fn agent(label: Option<&str>, digest: char, commits: usize) -> JoinAgent {
        JoinAgent {
            agent: label.map(str::to_owned),
            call: format!("{}-3", digest.to_string().repeat(64)),
            ending: Some(CallEnding::Completed),
            starting_commit: "a".repeat(40),
            start: None,
            sources: vec![Source {
                purpose: Purpose::Join,
                saved_because: None,
                branch: Some("work".into()),
                tip: digest.to_string().repeat(40),
                commits: (0..commits)
                    .map(|n| Commit {
                        id: digest.to_string().repeat(40),
                        subject: format!("part {n}"),
                    })
                    .collect(),
                in_starting_commits: Vec::new(),
                counted_elsewhere: 0,
            }],
            on_no_branch: Vec::new(),
            maker_unknown: Vec::new(),
            from_incomplete_agents: Vec::new(),
            folder: FolderContents {
                exists: true,
                ..FolderContents::default()
            },
            span: None,
            problem: None,
        }
    }
    fn plan_of(agents: Vec<JoinAgent>) -> JoinPlan {
        JoinPlan {
            run_id: "run".into(),
            run_status: RunStatus::BudgetExhausted,
            source_checkout: "/work".into(),
            starting_commits: vec!["a".repeat(40)],
            commits: CommitCounts {
                to_join: agents.iter().map(|a| a.sources[0].commits.len()).sum(),
                saved: 0,
                on_no_branch: 0,
            },
            agents,
            notes: Vec::new(),
            complete: true,
            not_in_it: Vec::new(),
            began: Began::default(),
        }
    }

    #[test]
    fn agents_that_share_a_label_or_have_none_are_told_apart() {
        let plan = plan_of(vec![
            agent(Some("fix"), 'b', 1),
            agent(Some("fix"), 'c', 2),
            agent(None, 'd', 1),
            agent(Some("docs"), 'e', 1),
        ]);
        assert_eq!(
            agent_names(&plan),
            [
                "fix [bbbbbbbb-3]",
                "fix [cccccccc-3]",
                "[dddddddd-3]",
                "docs"
            ]
        );
        assert_eq!(
            plan_text(&plan),
            "Run run (budget exhausted): 5 commits from 4 agents to join, starting from aaaaaaaaaaaa.

To join, in the order the agents finished:
  fix [bbbbbbbb-3]: bbbbbbbbbbbb part 0
  fix [cccccccc-3]: cccccccccccc part 0
  fix [cccccccc-3]: cccccccccccc part 1
  [dddddddd-3]:     dddddddddddd part 0
  docs:             eeeeeeeeeeee part 0

Agent folders:
  4 hold nothing uncommitted

This is a plan. Nothing was changed.
"
        );
    }

    #[test]
    fn a_folder_line_names_a_few_entries_and_counts_the_rest() {
        let mut one = agent(Some("busy"), 'b', 1);
        one.folder.changed = vec!["a.rs".into()];
        one.folder.untracked = (0..8).map(|n| format!("new-{n}")).collect();
        one.folder.ignored = vec!["local.env".into(), "notes.log".into()];
        assert_eq!(
            folder_lines(&plan_of(vec![one]), &["busy".to_owned()]),
            "  busy: 1 changed file not committed (a.rs), 8 new files or folders not committed (new-0, new-1, new-2, new-3, new-4, 3 more), 2 files or folders Git ignores (local.env, notes.log)\n"
        );
    }

    #[test]
    fn a_folder_that_could_not_be_read_is_not_called_clean() {
        let mut one = agent(Some("lost"), 'b', 1);
        one.problem = Some("cannot read\nwhat its folder holds".into());
        let mut plan = plan_of(vec![one]);
        plan.complete = false;
        let text = plan_text(&plan);
        assert!(!text.contains("uncommitted"), "{text}");
        assert!(
            text.ends_with(
                "\nThis plan is incomplete: some of the run's work could not be read.
  lost: cannot read\\nwhat its folder holds
This is a plan. Nothing was changed.
"
            ),
            "{text}"
        );
    }

    #[test]
    fn every_reason_not_to_plan_names_the_run() {
        for (error, part) in [
            (JoinError::Running, "is still running"),
            (
                JoinError::NotFinished(RunStatus::Interrupted),
                "was interrupted",
            ),
            (
                JoinError::NotFinished(RunStatus::Parked),
                "is parked: it waits for your answer",
            ),
            (JoinError::Unreadable("no git".into()), "no git"),
        ] {
            let text = refusal("run-1", &error);
            assert!(text.starts_with("run run-1"), "{text}");
            assert!(text.contains(part), "{text}");
        }
    }

    #[test]
    fn each_way_an_agent_can_end_has_its_own_words() {
        let mut one = agent(Some("a"), 'b', 1);
        let mut said = BTreeSet::new();
        for ending in [
            Some(CallEnding::CutShort),
            Some(CallEnding::Failed),
            Some(CallEnding::Stopped),
            Some(CallEnding::Skipped),
            Some(CallEnding::Unfinished),
            None,
        ] {
            one.ending = ending;
            said.insert(saved_note(&one, SavedBecause::AgentDidNotComplete));
        }
        assert_eq!(said.len(), 6);
    }
}
