//! Workflow commands run before terminal initialization and use the runner's file protocol.

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use clap::{Args, ColorChoice, Parser, Subcommand, ValueEnum};
use serde::Serialize;
use serde_json::{Value, json};
use talaria_app::{
    session_yes::{PlanLaunch, PlanRun},
    swarm_charter::{Launch, Launched},
};
use talaria_workflow::swarm::charter::file::is_charter_path;
use talaria_workflow::{
    engine::Effort,
    journal::{OnUnknown, Resolution},
    progress::swarm::{after_the_last_turn, is_out_of_turns},
    runner::{
        self, Refusal, ResumeRequest, RunExit, RunRequest, RunnerEvent, SpendView, StopExit,
        control::{GateChange, GateError, request_pause, request_unpause},
        execute,
        plan_starts::{EarlierRun, begin_alone, plan_runs},
        runs::GateState,
        runs_dir_flag,
    },
    schedule::BudgetKind,
    swarm::limits::Limits,
    tokens::tokens_text,
};

use crate::args::{neutralise, required_path, required_text};

#[path = "workflow_builtins.rs"]
pub mod builtins;
#[path = "workflow_compile.rs"]
mod compile_command;

/// How often `workflow result --wait` looks at the run.
const RESULT_POLL: Duration = Duration::from_secs(1);
const MAX_WORKFLOW_ARGS_BYTES: u64 = 1024 * 1024;

fn invalid_args_file(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn open_args_file(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        let fd = rustix::fs::open(
            path,
            rustix::fs::OFlags::RDONLY
                | rustix::fs::OFlags::CLOEXEC
                | rustix::fs::OFlags::NOFOLLOW
                | rustix::fs::OFlags::NONBLOCK,
            rustix::fs::Mode::empty(),
        )?;
        Ok(File::from(fd))
    }
    #[cfg(not(unix))]
    {
        File::open(path)
    }
}

fn read_args_file(path: &Path) -> io::Result<String> {
    let before = fs::metadata(path)?;
    if !before.is_file() || before.len() > MAX_WORKFLOW_ARGS_BYTES {
        return Err(invalid_args_file(
            "workflow arguments must be a regular UTF-8 file no larger than 1 MiB",
        ));
    }
    let file = open_args_file(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() || opened.len() > MAX_WORKFLOW_ARGS_BYTES {
        return Err(invalid_args_file(
            "workflow arguments must be a regular UTF-8 file no larger than 1 MiB",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if opened.dev() != before.dev() || opened.ino() != before.ino() {
            return Err(invalid_args_file(
                "workflow arguments changed while the file was opened",
            ));
        }
    }
    let mut bytes = Vec::new();
    file.take(MAX_WORKFLOW_ARGS_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_WORKFLOW_ARGS_BYTES {
        return Err(invalid_args_file(
            "workflow arguments exceed the 1 MiB limit",
        ));
    }
    String::from_utf8(bytes)
        .map_err(|_| invalid_args_file("workflow arguments are not valid UTF-8"))
}

#[cfg(test)]
mod file_input_tests {
    use super::*;

    #[test]
    fn workflow_arguments_are_regular_utf8_and_bounded() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("args.json");
        fs::write(&path, br#"{"answer":42}"#).unwrap();
        assert_eq!(read_args_file(&path).unwrap(), r#"{"answer":42}"#);

        fs::write(&path, [0xff]).unwrap();
        assert_eq!(
            read_args_file(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );

        File::create(&path)
            .unwrap()
            .set_len(MAX_WORKFLOW_ARGS_BYTES + 1)
            .unwrap();
        assert_eq!(
            read_args_file(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            read_args_file(temp.path()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[cfg(unix)]
    #[test]
    fn workflow_argument_open_does_not_wait_or_follow_a_link() {
        let temp = tempfile::tempdir().unwrap();
        let pipe = temp.path().join("args.pipe");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );
        let file = open_args_file(&pipe).unwrap();
        assert!(!file.metadata().unwrap().is_file());

        let target = temp.path().join("args.json");
        fs::write(&target, b"{}").unwrap();
        let link = temp.path().join("args.link");
        std::os::unix::fs::symlink(target, &link).unwrap();
        assert!(open_args_file(&link).is_err());
    }
}

#[derive(Clone, Debug, Parser)]
#[command(
    name = "talaria workflow",
    bin_name = "talaria workflow",
    color = ColorChoice::Never,
    about = "Manage local workflow runs. Use --local when a default remote is configured."
)]
pub struct WorkflowArgs {
    /// Use local Hermes even when a default remote is configured.
    #[arg(long, global = true)]
    pub local: bool,
    /// Select a local Hermes profile for commands that use one.
    #[arg(long, global = true, value_parser = required_text)]
    pub profile: Option<String>,
    #[command(subcommand)]
    pub command: WorkflowCommand,
}
#[derive(Clone, Debug, Subcommand)]
pub enum WorkflowCommand {
    /// Install, inspect or remove the workflow skill that teaches Hermes to use this command.
    Skill(crate::workflow_skill::SkillArgs),
    /// Show the models and providers a workflow run could use, and what is left of their limits.
    Roster(crate::workflow_roster::RosterArgs),
    /// List, show, install or check the workflows that ship with Talaria.
    Builtins(builtins::BuiltinArgs),
    /// Start a workflow run from a script, a named workflow or an approved Hyper plan.
    Run(Box<RunArgs>),
    /// Continue a run that stopped, using its saved journal.
    Resume(ResumeArgs),
    /// List recent runs with their status, progress and spend.
    List(ListArgs),
    /// Stop a running workflow.
    Stop(StopArgs),
    /// Hold a running run's new agent turns. Turns that already started finish; nothing new
    /// starts until `workflow unpause`.
    Pause(GateArgs),
    /// Let a paused run start agent turns again.
    Unpause(GateArgs),
    /// Answer an agent call a run parked because its outcome is unknown or because it was
    /// stopped: fail it, run it again, abort the run, or use the stopped agent's next reply.
    Resolve(ResolveArgs),
    /// Leave a note for a running swarm. It is read at the start of the next turn of whom it is for,
    /// and interrupts nobody.
    Note(NoteArgs),
    /// Give a swarm more tokens, money or turns, while it runs or before you resume it. This says
    /// what it can cost and asks first.
    Raise(RaiseArgs),
    /// Let a role of the swarm of a run use one more model, for example when every model that it
    /// may use has reached its limit. It asks first, and the limits stay.
    AddModel(AddModelArgs),
    /// Move one piece of a running swarm to a stronger or weaker step of its models, from its next
    /// turn. This says what it means and asks first.
    Step(StepArgs),
    /// Stop one piece of a running swarm. Its work is kept, and the coordinator is told that you
    /// stopped it.
    StopPiece(StopPieceArgs),
    /// Ask a finished run to run a failed agent again; `workflow resume` then runs it while
    /// finished agents stay kept.
    Restart(RestartArgs),
    /// Print a finished run's result, or with --agent the value one agent returned, read from
    /// the run's folder. It never starts or resumes anything.
    Result(ResultArgs),
    /// Post what a review found on its pull request, after it has shown you the text and you typed
    /// yes.
    PostReview(crate::workflow_post_review::PostReviewArgs),
    /// Validate a saved file against a finished worker's original schema and keep it with the failed attempt.
    RecoverReport {
        /// The run's id, as workflow list shows it, or the path of its folder.
        #[arg(value_name = "RUN", value_parser = required_text)]
        target: String,
        /// The failed worker's label or key.
        #[arg(long, value_parser = required_text)]
        agent: String,
        /// Path relative to this worker's isolated worktree.
        #[arg(long, value_parser = required_text)]
        file: String,
        /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
        /// configuration folder.
        #[arg(long, value_parser = required_path)]
        runs_dir: Option<PathBuf>,
    },
    /// Turn a workflow's agent calls into kanban board cards. Kanban boards only; it does not
    /// validate a script, so use `check` for that.
    Compile(CompileArgs),
    /// Check a script for problems before a run: meta block, syntax, agent options and tier
    /// names. Starts no agent and does not contact the gateway.
    Check(crate::workflow_check::CheckArgs),
    /// Show how to join a finished run's work, or join it into one new branch: the commits its
    /// agents left, in order, and what each agent's folder still holds.
    Join(crate::workflow_join::JoinArgs),
    /// List or remove the git worktrees and branches that runs keep for review.
    Worktrees(crate::workflow_worktrees::WorktreesArgs),
    /// Show the lessons earlier agents recorded about workflow runs, or record one.
    Lessons(crate::workflow_lessons::LessonsArgs),
}
#[derive(Clone, Debug, Args)]
pub struct CompileArgs {
    /// The workflow script whose agent calls become cards.
    #[arg(value_name = "SCRIPT", value_parser = required_path)]
    pub script: PathBuf,
    /// The kanban board the cards go to.
    #[arg(long, default_value = "default", value_parser = required_text)]
    pub board: String,
    /// Tenant to record on each card.
    #[arg(long, value_parser = required_text)]
    pub tenant: Option<String>,
    /// The script's arguments, as a JSON object.
    #[arg(long)]
    pub args: Option<String>,
    /// Hermes profile whose gateway holds the board. A saved default profile takes
    /// precedence over the script's fallback profile.
    #[arg(long, value_parser = required_text)]
    pub profile: Option<String>,
    /// The git repository that calls using a worktree are tied to.
    #[arg(long, value_parser = required_path)]
    pub repo: Option<PathBuf>,
    /// Print what would be created and create nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Create the cards without asking the board's dispatcher to start them.
    #[arg(long)]
    pub no_dispatch: bool,
}
#[derive(Clone, Debug, Args)]
pub struct RunArgs {
    /// SHA-256 of the reviewed .plan.json file, required when launching a Hyper plan.
    #[arg(long, conflicts_with_all = ["foreground_child", "args", "args_file"])]
    pub plan_revision: Option<String>,
    /// SHA-256 of the reviewed .charter.json file, required when starting a swarm from one.
    #[arg(long, conflicts_with_all = ["foreground_child", "args", "args_file", "budget_tokens", "from_node", "plan_revision"])]
    pub charter_revision: Option<String>,
    /// Run this Hyper assignment and all assignments that depend on it.
    #[arg(long, value_name = "ID", value_parser = required_text, requires = "prior_run", conflicts_with = "foreground_child")]
    pub from_node: Option<String>,
    /// Reuse verified completed assignments from this Hyper run.
    #[arg(long, value_name = "RUN-ID", value_parser = required_text, requires = "from_node", conflicts_with = "foreground_child")]
    pub prior_run: Option<String>,
    /// A script file, the name of a workflow in the workflows folder, or a reviewed
    /// .plan.json or .charter.json file.
    #[arg(value_name="SCRIPT",value_parser=required_path,required_unless_present="foreground_child",conflicts_with="foreground_child")]
    pub script: Option<PathBuf>,
    /// Start the run in the background and return once it has started.
    #[arg(long, conflicts_with = "foreground_child")]
    pub detach: bool,
    /// Print each event as one JSON object on its own line instead of text.
    #[arg(long)]
    pub json: bool,
    /// The script's arguments, as JSON.
    #[arg(long, conflicts_with = "args_file")]
    pub args: Option<String>,
    /// Read the script's arguments, as JSON, from this file.
    #[arg(long,value_parser=required_path)]
    pub args_file: Option<PathBuf>,
    /// Hermes profile the run's agents use.
    #[arg(long,default_value="default",value_parser=required_text)]
    pub profile: String,
    /// The model the session runs on; calls that name no model or tier use it.
    #[arg(long, value_parser = required_text, requires = "session_provider", conflicts_with = "foreground_child")]
    pub session_model: Option<String>,
    /// The provider of `--session-model`.
    #[arg(long, value_parser = required_text, requires = "session_model", conflicts_with = "foreground_child")]
    pub session_provider: Option<String>,
    /// Staffing table to use, in place of staffing.toml in Talaria's configuration folder.
    #[arg(long,value_parser=required_path)]
    pub staffing: Option<PathBuf>,
    /// Folder the agents work in, in place of the current folder.
    #[arg(long,value_parser=required_path)]
    pub cwd: Option<PathBuf>,
    /// Token limit for the run. Cache reads are not counted. Agents past it are refused or
    /// stopped.
    #[arg(long,value_parser=clap::value_parser!(u64).range(1..))]
    pub budget_tokens: Option<u64>,
    /// Spending limit for the run, in US dollars. Agents past it are refused or stopped.
    #[arg(long,value_parser=positive_money)]
    pub budget_usd: Option<f64>,
    /// What happens to an agent call whose outcome is unknown: wait for `workflow resolve`, or
    /// fail it.
    #[arg(long,default_value="wait",value_parser=["wait","fail"])]
    pub on_unknown: String,
    /// Write the run's gateway frames to this file.
    #[arg(long,value_parser=required_path)]
    pub record: Option<PathBuf>,
    /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
    /// configuration folder.
    #[arg(long,value_parser=required_path)]
    pub runs_dir: Option<PathBuf>,
    /// Folder that named workflows are looked up in, in place of workflows/ in Talaria's
    /// configuration folder.
    #[arg(long,value_parser=required_path)]
    pub workflows_dir: Option<PathBuf>,
    /// Internal: run as the process that `--detach` starts.
    #[arg(long, hide = true, requires = "run_dir")]
    pub foreground_child: bool,
    /// Internal: add to the `--record` file instead of starting it.
    #[arg(long, hide = true, requires_all = ["foreground_child", "record"])]
    pub record_append: bool,
    /// Internal: the run folder the process that `--detach` starts works from.
    #[arg(long,hide=true,value_parser=required_path,requires="foreground_child")]
    pub run_dir: Option<PathBuf>,
}
#[derive(Clone, Debug, Args)]
pub struct ResumeArgs {
    /// The run's id, as workflow list shows it, or the path of its folder.
    #[arg(value_name="RUN",value_parser=required_text)]
    pub target: String,
    /// Continue with this script, in place of the one the run saved.
    #[arg(long,value_parser=required_path)]
    pub script: Option<PathBuf>,
    /// Staffing table to use, in place of staffing.toml in Talaria's configuration folder.
    #[arg(long,value_parser=required_path)]
    pub staffing: Option<PathBuf>,
    /// Folder the agents work in, in place of the one the run started with.
    #[arg(long,value_parser=required_path)]
    pub cwd: Option<PathBuf>,
    /// Token limit for the run. Cache reads are not counted. Agents past it are refused or
    /// stopped.
    #[arg(long,value_parser=clap::value_parser!(u64).range(1..))]
    pub budget_tokens: Option<u64>,
    /// Spending limit for the run, in US dollars. Agents past it are refused or stopped.
    #[arg(long,value_parser=positive_money)]
    pub budget_usd: Option<f64>,
    /// Write the run's gateway frames to this file.
    #[arg(long,value_parser=required_path)]
    pub record: Option<PathBuf>,
    /// Print each event as one JSON object on its own line instead of text.
    #[arg(long)]
    pub json: bool,
    /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
    /// configuration folder.
    #[arg(long,value_parser=required_path)]
    pub runs_dir: Option<PathBuf>,
    /// Folder that named workflows are looked up in, in place of workflows/ in Talaria's
    /// configuration folder.
    #[arg(long,value_parser=required_path)]
    pub workflows_dir: Option<PathBuf>,
}
#[derive(Clone, Debug, Args)]
pub struct ListArgs {
    /// Print the rows as one JSON array on one line (docs/formats/workflow-list-v1.md).
    #[arg(long)]
    pub json: bool,
    /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
    /// configuration folder.
    #[arg(long,value_parser=required_path)]
    pub runs_dir: Option<PathBuf>,
    /// The most runs to list.
    #[arg(long, default_value_t = 20)]
    pub limit: u64,
}
#[derive(Clone, Debug, Args)]
pub struct StopArgs {
    /// The run's id, as workflow list shows it, or the path of its folder.
    #[arg(value_name="RUN",value_parser=required_text)]
    pub target: String,
    /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
    /// configuration folder.
    #[arg(long,value_parser=required_path)]
    pub runs_dir: Option<PathBuf>,
    /// Seconds to wait for the stop to be confirmed.
    #[arg(long, default_value_t = 35)]
    pub timeout: u64,
}
#[derive(Clone, Debug, Args)]
pub struct GateArgs {
    /// The run's id, as workflow list shows it, or the path of its folder.
    #[arg(value_name = "RUN", value_parser = required_text)]
    pub target: String,
    /// Print one JSON object instead of text.
    #[arg(long)]
    pub json: bool,
    /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
    /// configuration folder.
    #[arg(long, value_parser = required_path)]
    pub runs_dir: Option<PathBuf>,
}
#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum ResolutionArg {
    /// The call fails, and the script gets null for it.
    Fail,
    /// The call runs again as a new paid attempt.
    Rerun,
    /// The execution ends.
    Abort,
    /// For an agent that was stopped: its session's next reply becomes its result.
    UseReply,
    /// For a swarm whose last check came to no answer, or whose verifier did not see every
    /// criterion as met: it ends as done, and the result says what was not shown.
    Accept,
}
#[derive(Clone, Debug, Args)]
pub struct RestartArgs {
    /// The run's id, as workflow list shows it, or the path of its folder.
    #[arg(value_name = "RUN", value_parser = required_text)]
    pub target: String,
    /// The failed agent's label or key.
    #[arg(value_name = "AGENT", value_parser = required_text, required_unless_present = "all_failed", conflicts_with = "all_failed")]
    pub agent: Option<String>,
    /// Ask for every failed agent of the run.
    #[arg(long)]
    pub all_failed: bool,
    /// Print one JSON object instead of text.
    #[arg(long)]
    pub json: bool,
    /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
    /// configuration folder.
    #[arg(long, value_parser = required_path)]
    pub runs_dir: Option<PathBuf>,
}
#[derive(Clone, Debug, Args)]
pub struct ResultArgs {
    /// The run's id, as workflow list shows it, or the path of its folder.
    #[arg(value_name = "RUN", value_parser = required_text)]
    pub target: String,
    /// The agent's label or key. Omit to read the run's own result.
    #[arg(long, value_parser = required_text)]
    pub agent: Option<String>,
    /// Wait until the run has ended or stopped, then print its result.
    #[arg(long, conflicts_with = "agent")]
    pub wait: bool,
    /// Print one JSON document instead of text.
    #[arg(long)]
    pub json: bool,
    /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
    /// configuration folder.
    #[arg(long, value_parser = required_path)]
    pub runs_dir: Option<PathBuf>,
}
#[derive(Clone, Debug, Args)]
pub struct ResolveArgs {
    /// The run's id, as workflow list shows it, or the path of its folder.
    #[arg(value_name="RUN",value_parser=required_text)]
    pub target: String,
    /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
    /// configuration folder.
    #[arg(long,value_parser=required_path)]
    pub runs_dir: Option<PathBuf>,
    /// The parked call's key, as the run's `needs operator` line gives it.
    #[arg(long,value_parser=required_text)]
    pub key: String,
    /// The parked call's attempt number, from the same line.
    #[arg(long)]
    pub attempt: u32,
    /// The parked call's episode number, from the same line.
    #[arg(long)]
    pub episode: u32,
    /// What happens to the parked call.
    #[arg(long, value_enum)]
    pub resolution: ResolutionArg,
}
#[derive(Clone, Debug, Args)]
pub struct NoteArgs {
    /// The run's id, as workflow list shows it, or the path of its folder.
    #[arg(value_name = "RUN", value_parser = required_text)]
    pub target: String,
    /// What you want to say, as one argument in quotes.
    #[arg(value_name = "TEXT", value_parser = required_text)]
    pub text: String,
    /// Who reads it: coordinator, a worker such as @parser, or all for the coordinator and every
    /// worker.
    #[arg(long, value_name = "NAME", default_value = "coordinator", value_parser = required_text)]
    pub to: String,
    /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
    /// configuration folder.
    #[arg(long, value_parser = required_path)]
    pub runs_dir: Option<PathBuf>,
    /// Print one JSON object instead of text.
    #[arg(long)]
    pub json: bool,
}
#[derive(Clone, Debug, Args)]
pub struct RaiseArgs {
    /// The run's id, as workflow list shows it, or the path of its folder.
    #[arg(value_name = "RUN", value_parser = required_text)]
    pub target: String,
    /// The new limit on the tokens of the whole run.
    #[arg(long, value_name = "N")]
    pub tokens: Option<u64>,
    /// The new limit on the money of the whole run.
    #[arg(long, value_name = "N", value_parser = positive_money)]
    pub usd: Option<f64>,
    /// The new limit on the turns of the swarm.
    #[arg(long, value_name = "N")]
    pub turns: Option<u32>,
    /// Raise without a question what this revision names. A run of the command without it says the
    /// revision.
    #[arg(long, value_name = "SHA256", value_parser = required_text)]
    pub charter_revision: Option<String>,
    /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
    /// configuration folder.
    #[arg(long, value_parser = required_path)]
    pub runs_dir: Option<PathBuf>,
    /// Print one JSON object instead of text.
    #[arg(long)]
    pub json: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum RoleArg {
    // A charter names them `worker`.
    #[value(alias = "worker")]
    Workers,
    Coordinator,
    Verifier,
}
#[derive(Clone, Debug, Args)]
pub struct AddModelArgs {
    /// The run's id, as workflow list shows it, or the path of its folder.
    #[arg(value_name = "RUN", value_parser = required_text)]
    pub target: String,
    /// The model, by the name that Hermes has for it.
    #[arg(long, value_name = "NAME", value_parser = required_text)]
    pub model: String,
    /// The provider of the model, by the name that Hermes has for it.
    #[arg(long, value_name = "NAME", value_parser = required_text)]
    pub provider: String,
    /// How hard the model thinks: none, minimal, low, medium, high, xhigh, max or ultra.
    #[arg(long, value_name = "LEVEL", value_parser = effort)]
    pub effort: Effort,
    /// Who may use it.
    #[arg(long, value_enum, default_value_t = RoleArg::Workers)]
    pub role: RoleArg,
    /// Which step of the workers gets it, from 1 for the weakest. It is needed only where the
    /// charter has several.
    #[arg(long, value_name = "N")]
    pub step: Option<usize>,
    /// Add without a question what this revision names. A run of the command without it says the
    /// revision.
    #[arg(long, value_name = "SHA256", value_parser = required_text)]
    pub charter_revision: Option<String>,
    /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
    /// configuration folder.
    #[arg(long, value_parser = required_path)]
    pub runs_dir: Option<PathBuf>,
    /// Print one JSON object instead of text.
    #[arg(long)]
    pub json: bool,
}
fn effort(word: &str) -> Result<Effort, String> {
    Effort::parse(word).ok_or_else(|| {
        let words = Effort::ALL.map(Effort::word).join(", ");
        format!("there are these levels: {words}")
    })
}
#[derive(Clone, Debug, Args)]
pub struct StepArgs {
    /// The run's id, as workflow list shows it, or the path of its folder.
    #[arg(value_name = "RUN", value_parser = required_text)]
    pub target: String,
    /// The id of the piece, as the screen and the board show it.
    #[arg(value_name = "PIECE", value_parser = required_text)]
    pub piece: String,
    /// The step, from 1 for the weakest.
    #[arg(value_name = "STEP")]
    pub step: usize,
    /// Do without a question what this revision names. A run of the command without it says the
    /// revision.
    #[arg(long, value_name = "SHA256", value_parser = required_text)]
    pub charter_revision: Option<String>,
    /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
    /// configuration folder.
    #[arg(long, value_parser = required_path)]
    pub runs_dir: Option<PathBuf>,
    /// Print one JSON object instead of text.
    #[arg(long)]
    pub json: bool,
}
#[derive(Clone, Debug, Args)]
pub struct StopPieceArgs {
    /// The run's id, as workflow list shows it, or the path of its folder.
    #[arg(value_name = "RUN", value_parser = required_text)]
    pub target: String,
    /// The id of the piece, as the screen and the board show it.
    #[arg(value_name = "PIECE", value_parser = required_text)]
    pub piece: String,
    /// Folder that holds the run folders, in place of TALARIA_RUNS_DIR or runs/ in Talaria's
    /// configuration folder.
    #[arg(long, value_parser = required_path)]
    pub runs_dir: Option<PathBuf>,
    /// Print one JSON object instead of text.
    #[arg(long)]
    pub json: bool,
}
fn positive_money(text: &str) -> Result<f64, String> {
    text.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .ok_or_else(|| "expected a finite amount above zero".into())
}
/// What a person types after `talaria workflow`, as help, the shell completions and the manual
/// page show it: the parser's own grammar without the options that `workflow run --detach`
/// passes to the process it starts. [`parse`] still takes those.
pub fn command() -> clap::Command {
    <WorkflowArgs as clap::CommandFactory>::command().mut_subcommands(|command| {
        if command.get_name() == "run" {
            typed_run(&command)
        } else {
            command
        }
    })
}

/// `workflow run` with its hidden options left out.
fn typed_run(run: &clap::Command) -> clap::Command {
    let mut typed = clap::Command::new("run");
    if let Some(about) = run.get_about() {
        typed = typed.about(about.clone());
    }
    if let Some(about) = run.get_long_about() {
        typed = typed.long_about(about.clone());
    }
    for argument in run.get_arguments() {
        typed = if argument.is_hide_set() {
            // The rules of the other options name this one. An empty group answers to the
            // name, so those rules stay as the parser has them and take nothing.
            typed.group(clap::ArgGroup::new(argument.get_id().clone()))
        } else {
            typed.arg(argument.clone())
        };
    }
    typed
}

pub fn parse(args: &[String]) -> Result<WorkflowArgs, clap::Error> {
    parse_with_profile(args, None)
}

fn parse_with_profile(
    args: &[String],
    default_profile: Option<&str>,
) -> Result<WorkflowArgs, clap::Error> {
    let input = args
        .strip_prefix(&["talaria".into(), "workflow".into()])
        .or_else(|| args.strip_prefix(&["workflow".into()]))
        .unwrap_or(args);
    // Pass the saved choice through the same global option as a typed name so
    // nested commands receive it ahead of their built-in defaults.
    let fallback = default_profile
        .filter(|_| !crate::setup_cmd::has_explicit_profile_flag(input))
        .map(|name| format!("--profile={name}"));
    WorkflowArgs::try_parse_from(
        std::iter::once("talaria workflow".into())
            .chain(fallback)
            .chain(input.iter().cloned()),
    )
}
fn absolute(path: PathBuf) -> io::Result<PathBuf> {
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}
/// True for a missing or empty list of agents, which the final object leaves out.
fn is_unlisted(list: &&Value) -> bool {
    list.as_array().is_none_or(Vec::is_empty)
}
/// The failed and cut short agents as plain lines, or nothing when there are none.
fn agent_attention_text(failed: &Value, cut_short: &Value) -> String {
    let mut text = String::new();
    for (title, list) in [("Failed agents", failed), ("Cut short agents", cut_short)] {
        let Some(list) = list.as_array().filter(|list| !list.is_empty()) else {
            continue;
        };
        text.push_str(&format!("{title}:\n"));
        for note in list {
            text.push_str(&format!(
                "  {}: {}\n",
                safe(note["label"].as_str().unwrap_or("agent")),
                safe(note["reason"].as_str().unwrap_or("no reason given"))
            ));
        }
    }
    text
}
/// What the run left behind in agent folders, as plain lines, or nothing when there is none:
/// untracked work found on an agent's route, and folders with uncommitted changes.
fn leftovers_text(untracked: &Value, leftover: &Value) -> String {
    let mut text = String::new();
    if let Some(list) = untracked.as_array().filter(|list| !list.is_empty()) {
        text.push_str("Untracked work found on agent routes:\n");
        for note in list {
            text.push_str(&format!("  {}\n", safe(note.as_str().unwrap_or_default())));
        }
    }
    let list = leftover.as_array().map(Vec::as_slice).unwrap_or_default();
    let (in_place, worktrees): (Vec<&Value>, Vec<&Value>) =
        list.iter().partition(|folder| folder["in_place"] == true);
    let (tried_out, worktrees): (Vec<&Value>, Vec<&Value>) =
        (worktrees.into_iter()).partition(|folder| folder["tried_out"] == true);
    for (title, folders) in [
        (
            "Uncommitted changes left in agent working folders:\n",
            worktrees,
        ),
        (
            "What agents of the swarm only tried out in their folders (no part of the work):\n",
            tried_out,
        ),
    ] {
        if folders.is_empty() {
            continue;
        }
        text.push_str(title);
        for folder in folders {
            let changes = match folder["changed_files"].as_u64().unwrap_or(0) {
                0 => "git could not count the changes".to_owned(),
                1 => "1 changed file".to_owned(),
                n => format!("{n} changed files"),
            };
            let saved = folder["saved_branch"]
                .as_str()
                .map(|b| format!("; a copy is saved on branch {}", safe(b)))
                .unwrap_or_default();
            text.push_str(&format!(
                "  {}: {changes}{saved}\n",
                safe(folder["path"].as_str().unwrap_or("unknown folder"))
            ));
        }
    }
    if !in_place.is_empty() {
        text.push_str("Folders agents ran in without worktree isolation (anything they changed is already there; nothing was saved):\n");
        for folder in in_place {
            let agents: Vec<String> = folder["agents"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).map(safe).collect())
                .unwrap_or_default();
            text.push_str(&format!(
                "  {}: {}\n",
                safe(folder["path"].as_str().unwrap_or("unknown folder")),
                if agents.is_empty() {
                    "agents".to_owned()
                } else {
                    agents.join(", ")
                }
            ));
        }
    }
    text
}
pub fn safe(text: &str) -> String {
    let mut prepared = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\n' => prepared.push_str("\\n"),
            '\r' => prepared.push_str("\\r"),
            other => prepared.push(other),
        }
    }
    talaria_core::text::sanitize_with_options(
        &prepared,
        talaria_core::text::SanitizeOptions::CLI,
        talaria_core::text::Replacement::Char('?'),
    )
    .into_owned()
}
pub(crate) fn safe_multiline(text: &str) -> String {
    talaria_core::text::sanitize_with_options(
        text,
        talaria_core::text::SanitizeOptions::LAYOUT,
        talaria_core::text::Replacement::Char('?'),
    )
    .into_owned()
}
pub(crate) fn fail(text: impl std::fmt::Display, code: u8) -> u8 {
    eprintln!("{}", safe(&text.to_string()));
    code
}
/// The revision that was approved names something else than what is there now, which is `text`.
fn outdated(why: &str, text: &str) -> u8 {
    eprintln!("{}. This is how it stands:", safe(why));
    text.lines().for_each(|line| eprintln!("{}", safe(line)));
    1
}
/// True when `path` or one of its ancestors holds a `.git` entry (a folder, or the file a
/// linked worktree uses).
fn inside_git_repository(path: &Path) -> bool {
    path.ancestors().any(|dir| dir.join(".git").exists())
}
/// A warning, not a refusal: the bootstrap pattern runs its first agent here without isolation.
fn outside_git_warning(cwd: &Path) -> Option<String> {
    if inside_git_repository(cwd) {
        return None;
    }
    Some(format!(
        "warning: the working folder {} is not inside a git repository. Agents with isolation: 'worktree' will fail here. To start a new project, make the script's first agent run without isolation (the run's --cwd is that folder) and have it do only `git init` and an initial commit; give every later agent worktree isolation.",
        cwd.display()
    ))
}
fn exit_code(exit: RunExit) -> u8 {
    u8::try_from(exit.code).unwrap_or(1)
}

pub fn render_list(runs: &[runner::RunSummary], json_mode: bool) -> String {
    if json_mode {
        return format!(
            "{}\n",
            serde_json::to_string(runs).unwrap_or_else(|_| "[]".into())
        );
    }
    let mut text = String::new();
    for run in runs {
        let parked = if run.parked > 0 {
            format!("  parked {}", run.parked)
        } else {
            String::new()
        };
        let gate = match run.gate {
            Some(GateState::Paused) => "  gate paused",
            Some(GateState::Unknown) => "  gate unknown",
            Some(GateState::Open) | None => "",
        };
        let tokens = run.tokens_spent.map_or_else(
            || "tokens -".into(),
            |v| {
                tokens_text(
                    v,
                    run.cache_read_tokens.unwrap_or_default(),
                    run.cache_unknown_turns,
                    |n| n.to_string(),
                )
            },
        );
        let money = run
            .money_spent_usd
            .map_or_else(|| "-".into(), |v| format!("${v:.2}"));
        let timestamp =
            time::OffsetDateTime::from_unix_timestamp(run.started_at_ms.div_euclid(1000))
                .ok()
                .and_then(|time| {
                    time.format(&time::format_description::well_known::Rfc3339)
                        .ok()
                })
                .unwrap_or_else(|| "1970-01-01T00:00:00Z".into());
        text.push_str(&format!(
            "{}  {}  {}{}  agents {}/{}{}{}  {}  money {}  {}  {}\n",
            safe(&run.run_id),
            safe(&run.name),
            run.status.label(),
            gate,
            run.agents_finished,
            run.agents_total_known,
            parked,
            attention_marks(&run.attention),
            tokens,
            money,
            timestamp,
            safe(&run.run_dir)
        ));
        if let Some(warning) = &run.warning {
            text.push_str(&format!("warning: {}\n", safe(warning)));
        }
    }
    text
}
struct Renderer {
    json: bool,
    single_document: bool,
    dir: Option<PathBuf>,
    failed: bool,
}
impl Renderer {
    fn new(json: bool) -> Self {
        Self {
            json,
            single_document: false,
            dir: None,
            failed: false,
        }
    }
    fn json(&mut self, value: &impl Serialize) {
        let mut out = io::stdout().lock();
        if serde_json::to_writer(&mut out, value)
            .and_then(|_| out.write_all(b"\n").map_err(serde_json::Error::io))
            .is_err()
            || out.flush().is_err()
        {
            self.failed = true;
        }
    }
    fn text(&mut self, text: &str) {
        let mut out = io::stdout().lock();
        if out
            .write_all(text.as_bytes())
            .and_then(|_| out.flush())
            .is_err()
        {
            self.failed = true;
        }
    }
    fn emit(&mut self, event: &RunnerEvent) {
        if let RunnerEvent::Diagnostic { text } = event {
            eprintln!("{}", safe(text));
            return;
        }
        match event {
            RunnerEvent::RunStarted { run_id, run_dir } => {
                self.dir = Some(run_dir.clone());
                if self.single_document {
                    return;
                }
                if self.json {
                    #[derive(Serialize)]
                    struct Started<'a> {
                        event: &'static str,
                        run_id: &'a str,
                        run_dir: &'a std::path::Path,
                    }
                    self.json(&Started {
                        event: "run_started",
                        run_id,
                        run_dir,
                    });
                } else {
                    self.text(&format!(
                        "run {} in {}\n",
                        safe(run_id),
                        safe(&run_dir.to_string_lossy())
                    ));
                }
            }
            RunnerEvent::Phase { title } => {
                if self.json {
                    self.json(&json!({"event":"phase","title":title}));
                } else {
                    self.text(&format!("phase: {}\n", safe(title)));
                }
            }
            RunnerEvent::Log { message } => {
                if self.single_document {
                    eprintln!("{}", safe(message));
                } else if self.json {
                    self.json(&json!({"event":"log","message":message}));
                } else {
                    self.text(&format!("log: {}\n", safe(message)));
                }
            }
            RunnerEvent::AgentStarted {
                label,
                model,
                provider,
            } => {
                if self.json {
                    self.json(&json!({"event":"agent_started","label":label,"model":model,"provider":provider}));
                } else {
                    self.text(&format!(
                        "agent {}: started ({} on {})\n",
                        safe(label),
                        safe(model),
                        safe(provider)
                    ));
                }
            }
            RunnerEvent::AgentFinished { label, state } => {
                if self.json {
                    self.json(&json!({"event":"agent_finished","label":label,"state":state}));
                } else {
                    self.text(&format!("agent {}: {}\n", safe(label), safe(state)));
                }
            }
            RunnerEvent::Scheduler(event) => {
                if self.json {
                    self.json(&json!({"event":"scheduler","value":event}));
                } else {
                    self.text(&format!("scheduler: {event}\n"));
                    let paused = event["provider"].as_str();
                    let paused = paused.filter(|_| event["event"] == "lane_paused");
                    let dir = self.dir.as_deref();
                    let closed = paused
                        .zip(dir)
                        .and_then(|(p, dir)| runner::closed_role(dir, p));
                    if let (Some(closed), Some(dir)) = (closed, dir) {
                        let command = add_model_line(dir);
                        self.text(&format!("{}. To add another: {command}\n", safe(&closed)));
                    }
                }
            }
            RunnerEvent::Parked {
                run_id,
                label,
                key,
                attempt,
                episode,
                cause,
                reason,
                choices,
                saved_branch,
            } => {
                let runs_dir = runs_dir_flag(self.dir.as_deref().and_then(Path::parent));
                let answer = format!(
                    "talaria workflow resolve {}{runs_dir} --key {} --attempt {attempt} --episode {episode} --resolution",
                    safe(run_id),
                    safe(key)
                );
                let use_reply = choices.iter().any(|c| c == "use-reply");
                // A swarm that makes no progress asks for itself, and is no agent.
                let who = if matches!(
                    cause.as_str(),
                    "stalled" | "no_route" | "no_answer" | "not_met"
                ) {
                    safe(label)
                } else {
                    format!("agent {}", safe(label))
                };
                if self.json {
                    #[derive(Serialize)]
                    struct Parked<'a> {
                        event: &'static str,
                        run_id: &'a str,
                        label: &'a str,
                        key: &'a str,
                        attempt: u32,
                        episode: u32,
                        cause: &'a str,
                        reason: &'a str,
                        waiting_for: &'static str,
                        choices: &'a [String],
                        answer: String,
                        #[serde(skip_serializing_if = "Option::is_none")]
                        use_reply: Option<&'static str>,
                        #[serde(skip_serializing_if = "Option::is_none")]
                        saved_branch: Option<&'a str>,
                    }
                    self.json(&Parked {
                        event: "parked",
                        run_id,
                        label,
                        key,
                        attempt: *attempt,
                        episode: *episode,
                        cause,
                        reason,
                        waiting_for: "operator",
                        choices,
                        answer: format!("{answer} <choice>"),
                        use_reply: use_reply.then_some(USE_REPLY_HELP),
                        saved_branch: saved_branch.as_deref(),
                    });
                } else {
                    self.text(&format!(
                        "needs operator: run {} {who} key {} attempt {attempt} episode {episode} - answer: {answer} {}\n",
                        safe(run_id),
                        safe(key),
                        choices.join("|")
                    ));
                    self.text(&format!(
                        "  {who} is parked ({}): {}\n  the run waits for this answer and nothing ends the wait for you\n",
                        safe(cause),
                        safe(reason)
                    ));
                    if use_reply {
                        self.text(&format!("  use-reply: {USE_REPLY_HELP}\n"));
                    }
                    if let Some(dir) = self.dir.as_deref().filter(|_| cause == "no_route") {
                        let command = add_model_line(dir);
                        self.text(&format!(
                            "  or add a model, and it goes on by itself: {command}\n"
                        ));
                    }
                    if let Some(branch) = saved_branch {
                        self.text(&format!(
                            "  its uncommitted work was saved to branch {}\n",
                            safe(branch)
                        ));
                    }
                }
            }
            RunnerEvent::WaitingForReply {
                run_id,
                label,
                key,
                session_id,
            } => {
                if self.json {
                    self.json(&waiting_for_reply_json(run_id, label, key, session_id));
                } else {
                    self.text(&waiting_for_reply_text(run_id, label, key, session_id));
                }
            }
            RunnerEvent::Finished {
                run_id,
                outcome,
                result,
                spend,
            } => self.finished(run_id, outcome, result.as_ref(), spend),
            RunnerEvent::Diagnostic { .. } => {}
        }
    }
    fn finished(&mut self, run_id: &str, outcome: &str, result: Option<&Value>, spend: &SpendView) {
        let run_attention = self
            .dir
            .as_deref()
            .map(runner::run_attention)
            .unwrap_or_default();
        #[derive(Clone, Copy, Serialize)]
        struct Evidence<'a> {
            #[serde(skip_serializing_if = "<[_]>::is_empty")]
            guardrail_halts: &'a [runner::runs::GuardrailHalt],
            #[serde(skip_serializing_if = "<[_]>::is_empty")]
            recovered_reports: &'a [runner::runs::ReportLink],
            #[serde(skip_serializing_if = "Option::is_none")]
            joined_work: Option<&'a runner::JoinedWork>,
        }
        let joined_work = self.dir.as_deref().and_then(runner::JoinedWork::of_run);
        let evidence = Evidence {
            guardrail_halts: &run_attention.guardrail_halts,
            recovered_reports: &run_attention.recovered_reports,
            joined_work: joined_work.as_ref(),
        };
        let saved = self
            .dir
            .as_ref()
            .and_then(|dir| fs::read(dir.join("outcome.json")).ok())
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .unwrap_or(Value::Null);
        // Agents that failed or were cut short come first, before the result they qualify.
        let failed_agents = &saved["failed_agents"];
        let cut_short_agents = &saved["cut_short_agents"];
        let untracked_work = &saved["untracked_work"];
        let leftover_edits = &saved["leftover_edits"];
        let attention = format!(
            "{}{}{}{}{}",
            agent_attention_text(failed_agents, cut_short_agents),
            leftovers_text(untracked_work, leftover_edits),
            joined_work
                .iter()
                .flat_map(|work| work.lines())
                .map(|line| format!("{line}\n"))
                .collect::<String>(),
            evidence
                .recovered_reports
                .iter()
                .map(|report| format!(
                    "Saved report: {} · {}\n",
                    safe(&report.label),
                    safe(&report.path)
                ))
                .collect::<String>(),
            evidence
                .guardrail_halts
                .iter()
                .map(|halt| format!(
                    "Warning: agent {}: {}.\n",
                    safe(&halt.label),
                    safe(&halt.reason)
                ))
                .collect::<String>()
        );
        #[derive(Serialize)]
        struct Completed<'a> {
            event: &'static str,
            run_id: &'a str,
            outcome: &'a str,
            #[serde(flatten)]
            evidence: Evidence<'a>,
            #[serde(skip_serializing_if = "is_unlisted")]
            cut_short_agents: &'a Value,
            #[serde(skip_serializing_if = "is_unlisted")]
            untracked_work: &'a Value,
            #[serde(skip_serializing_if = "is_unlisted")]
            leftover_edits: &'a Value,
            result: &'a Value,
            spend: &'a SpendView,
        }
        #[derive(Serialize)]
        struct CompletedWithFailures<'a> {
            event: &'static str,
            run_id: &'a str,
            outcome: &'a str,
            #[serde(flatten)]
            evidence: Evidence<'a>,
            reason: &'a str,
            failed_agents: &'a Value,
            #[serde(skip_serializing_if = "is_unlisted")]
            cut_short_agents: &'a Value,
            #[serde(skip_serializing_if = "is_unlisted")]
            untracked_work: &'a Value,
            #[serde(skip_serializing_if = "is_unlisted")]
            leftover_edits: &'a Value,
            result: &'a Value,
            summary: &'a Value,
            spend: &'a SpendView,
        }
        #[derive(Serialize)]
        struct Failed<'a> {
            event: &'static str,
            run_id: &'a str,
            outcome: &'a str,
            #[serde(flatten)]
            evidence: Evidence<'a>,
            error: &'a Value,
            #[serde(skip_serializing_if = "is_unlisted")]
            untracked_work: &'a Value,
            #[serde(skip_serializing_if = "is_unlisted")]
            leftover_edits: &'a Value,
            spend: &'a SpendView,
        }
        #[derive(Serialize)]
        struct Aborted<'a> {
            event: &'static str,
            run_id: &'a str,
            outcome: &'a str,
            #[serde(flatten)]
            evidence: Evidence<'a>,
            reason: &'a str,
            #[serde(skip_serializing_if = "is_unlisted")]
            untracked_work: &'a Value,
            #[serde(skip_serializing_if = "is_unlisted")]
            leftover_edits: &'a Value,
            spend: &'a SpendView,
        }
        match outcome {
            "completed" => {
                let result = result.unwrap_or(&Value::Null);
                if self.json {
                    self.json(&Completed {
                        event: "run_finished",
                        run_id,
                        outcome,
                        evidence,
                        cut_short_agents,
                        untracked_work,
                        leftover_edits,
                        result,
                        spend,
                    });
                } else {
                    self.text(&format!(
                        "{attention}Result:\n{}\n",
                        safe_multiline(
                            &serde_json::to_string_pretty(result).unwrap_or_else(|_| "null".into()),
                        )
                    ));
                }
            }
            "completed_with_failures" => {
                // The script returned, but at least one agent failed; the result is what the script made of that.
                let result = result.unwrap_or(&Value::Null);
                let reason = saved["reason"].as_str().unwrap_or("agents failed");
                if self.json {
                    self.json(&CompletedWithFailures {
                        event: "run_finished",
                        run_id,
                        outcome,
                        evidence,
                        reason,
                        failed_agents,
                        cut_short_agents,
                        untracked_work,
                        leftover_edits,
                        result,
                        summary: &saved["summary"],
                        spend,
                    });
                } else {
                    self.text(&format!(
                        "Completed with failures: {}.\n{attention}{}Result:\n{}\n",
                        safe(reason),
                        answer_so_far(result).unwrap_or_default(),
                        safe_multiline(
                            &serde_json::to_string_pretty(result).unwrap_or_else(|_| "null".into()),
                        )
                    ));
                }
            }
            "budget_exhausted" => {
                // The script returned, but the budget refused or stopped some of its agents.
                #[derive(Serialize)]
                struct Exhausted<'a> {
                    event: &'static str,
                    run_id: &'a str,
                    outcome: &'a str,
                    #[serde(flatten)]
                    evidence: Evidence<'a>,
                    #[serde(skip_serializing_if = "is_unlisted")]
                    failed_agents: &'a Value,
                    #[serde(skip_serializing_if = "is_unlisted")]
                    cut_short_agents: &'a Value,
                    #[serde(skip_serializing_if = "is_unlisted")]
                    untracked_work: &'a Value,
                    #[serde(skip_serializing_if = "is_unlisted")]
                    leftover_edits: &'a Value,
                    result: &'a Value,
                    reason: &'a str,
                    summary: &'a Value,
                    spend: &'a SpendView,
                }
                let result = result.unwrap_or(&Value::Null);
                let reason = saved["reason"].as_str().unwrap_or("budget exhausted");
                if self.json {
                    self.json(&Exhausted {
                        event: "run_finished",
                        run_id,
                        outcome,
                        evidence,
                        failed_agents,
                        cut_short_agents,
                        untracked_work,
                        leftover_edits,
                        result,
                        reason,
                        summary: &saved["summary"],
                        spend,
                    });
                } else {
                    let so_far = answer_so_far(result).filter(|_| result["status"] == "paused");
                    let result = match (so_far, serde_json::to_string_pretty(result)) {
                        (Some(text), _) => text.trim_end().to_owned(),
                        (None, Ok(text)) if !result.is_null() => {
                            format!("Result:\n{}", safe_multiline(&text))
                        }
                        _ => "There is no result yet.".into(),
                    };
                    self.text(&format!(
                        "Budget exhausted: {}. Agents refused: {}, stopped: {}.\n{attention}{result}\n",
                        safe(reason),
                        saved["summary"]["refused"].as_u64().unwrap_or(0),
                        saved["summary"]["stopped"].as_u64().unwrap_or(0),
                    ));
                }
                // It comes last, where the end of a long output still shows it. Programs read the
                // standard output in JSON mode, so there it goes beside it.
                let how = how_to_go_on(run_id, self.dir.as_deref(), reason, spend);
                if self.json {
                    eprint!("{how}");
                } else {
                    self.text(&how);
                }
            }
            "failed" => {
                if self.json {
                    self.json(&Failed {
                        event: "run_finished",
                        run_id,
                        outcome,
                        evidence,
                        error: &saved["error"],
                        untracked_work,
                        leftover_edits,
                        spend,
                    });
                } else {
                    self.text(&format!(
                        "Failed: {}: {}\n{}",
                        safe(saved["error"]["name"].as_str().unwrap_or("Error")),
                        safe(
                            saved["error"]["message"]
                                .as_str()
                                .unwrap_or("workflow failed")
                        ),
                        attention
                    ));
                }
            }
            _ => {
                let reason = saved["reason"].as_str().unwrap_or("interrupted");
                if self.json {
                    self.json(&Aborted {
                        event: "run_finished",
                        run_id,
                        outcome,
                        evidence,
                        reason,
                        untracked_work,
                        leftover_edits,
                        spend,
                    });
                } else {
                    self.text(&format!("Aborted: {}\n{}", safe(reason), attention));
                }
            }
        }
        if self.json && !self.single_document {
            let runs_dir = self.dir.as_deref().and_then(std::path::Path::parent);
            self.text(&format!(
                "{}\n",
                closing_line(run_id, outcome, spend, runs_dir, &run_attention)
            ));
        }
    }
}
/// Why a run's money is unknown, in what the code that built the spend knows. A live run's money
/// is unknown when no finished turn had a cost from Hermes or could be priced from the price list
/// (a price needs Hermes's input and output token split). A replayed run's spend comes from the
/// journal, which keeps only the costs Hermes reported, so it says that instead. Neither suggests
/// that setting tiers would fix it.
fn unknown_money_text(spend: &SpendView) -> String {
    if spend.tokens == 0 && spend.cache_read_tokens == 0 {
        "unknown (no agent turn has finished)".to_owned()
    } else if spend.money_source == "unrecorded" {
        "unknown (stored runs keep only costs Hermes reported)".to_owned()
    } else {
        "unknown (Hermes reported no cost; no turn could be priced)".to_owned()
    }
}
#[cfg(test)]
mod money_text_tests {
    use super::*;

    #[test]
    fn multiline_result_text_keeps_layout_and_neutralizes_terminal_controls() {
        let clean = safe_multiline("{\n  \"answer\": \"left\u{202e}right\"\n}\n");
        assert_eq!(clean, "{\n  \"answer\": \"left?right\"\n}\n");
        assert!(!clean.contains('\u{202e}'));
    }

    fn spend(tokens: u64, money_usd: Option<f64>) -> SpendView {
        SpendView {
            tokens,
            cache_read_tokens: 0,
            cache_unknown_turns: 0,
            money_usd,
            money_source: "none".into(),
        }
    }

    #[test]
    fn unknown_money_names_the_price_list_not_the_tiers() {
        let line = closing_line(
            "r1",
            "completed",
            &spend(500, None),
            None,
            &Default::default(),
        );
        assert!(
            line.contains("money unknown (Hermes reported no cost; no turn could be priced)"),
            "{line}"
        );
        assert!(!line.contains("tier"), "{line}");
        let mut replayed = spend(500, None);
        replayed.money_source = "unrecorded".into();
        let replay = closing_line("r1", "completed", &replayed, None, &Default::default());
        assert!(
            replay.contains("money unknown (stored runs keep only costs Hermes reported)"),
            "{replay}"
        );
        assert!(!replay.contains("no price"), "{replay}");
        let idle = closing_line("r1", "failed", &spend(0, None), None, &Default::default());
        assert!(
            idle.contains("money unknown (no agent turn has finished)"),
            "{idle}"
        );
        let known = closing_line(
            "r1",
            "completed",
            &spend(500, Some(0.5)),
            None,
            &Default::default(),
        );
        assert!(known.contains("money $0.5000 (none)"), "{known}");
    }
}
/// What `use-reply` does, printed with a parked stopped agent.
const USE_REPLY_HELP: &str = "continue the agent's Hermes session (for example type \"continue\" into it from a Talaria window); its next reply becomes the agent's result and is checked like any reply. Only a reply that arrives after the call parked counts: one that already came since then is used at once. A reply typed before the call parked, for example while no runner had the run open, is not used: type it again after answering.";
/// How to give the reply a use-reply answer waits for.
const WAITING_FOR_REPLY_HELP: &str = "continue the agent's Hermes session (for example type \"continue\" into it from a Talaria window); its reply becomes the agent's result. Nothing else ends this wait; talaria workflow stop ends the run.";
/// The JSON line for a use-reply answer that now waits for the agent's next reply.
fn waiting_for_reply_json(run_id: &str, label: &str, key: &str, session_id: &str) -> Value {
    json!({
        "event": "waiting_for_reply",
        "run_id": run_id,
        "label": label,
        "key": key,
        "session_id": session_id,
        "waiting_for": "operator",
        "how": WAITING_FOR_REPLY_HELP,
    })
}
/// The text for a use-reply answer that now waits for the agent's next reply.
fn waiting_for_reply_text(run_id: &str, label: &str, key: &str, session_id: &str) -> String {
    format!(
        "waiting for a reply: run {} agent {} key {} waits for the next reply on Hermes session {}\n  {WAITING_FOR_REPLY_HELP}\n",
        safe(run_id),
        safe(label),
        safe(key),
        safe(session_id)
    )
}
/// The short plain-text line printed after the `run_finished` object in JSON mode. Hermes keeps the
/// last 2,000 characters of a background command's output and then cuts back to the first newline,
/// so a single very long final line reached the lead as nothing; this line is always short (under
/// about 600 characters plus a custom runs folder's path), so it arrives whole.
///
/// `runs_dir` is the folder holding the run's own folder. When it is not the default one, the
/// printed `result` command names it, so the command works as printed.
fn closing_line(
    run_id: &str,
    outcome: &str,
    spend: &SpendView,
    runs_dir: Option<&std::path::Path>,
    attention: &runner::RunAttention,
) -> String {
    let money = match spend.money_usd {
        Some(usd) => format!("${usd:.4} ({})", short(&spend.money_source, 40)),
        None => unknown_money_text(spend),
    };
    format!(
        "run {} {}: {}, money {}.{}{} Full result: talaria workflow result --json{} {}",
        safe(run_id),
        safe(outcome),
        tokens_text(
            spend.tokens,
            spend.cache_read_tokens,
            spend.cache_unknown_turns,
            |n| n.to_string()
        ),
        money,
        script_sentence(attention),
        attention_sentence(attention),
        runs_dir_flag(runs_dir),
        safe(run_id)
    )
}
/// How to go on with a run that ended for its budget: the command, what its number means and, if
/// the run had a swarm, where to read what it found.
fn how_to_go_on(
    run_id: &str,
    dir: Option<&std::path::Path>,
    reason: &str,
    spend: &SpendView,
) -> String {
    let budgets = talaria_workflow::engine::budgets_to_raise(reason);
    let options = budgets.iter().map(|budget| {
        let spent = match budget {
            BudgetKind::Tokens => Some(spend.tokens.to_string()),
            BudgetKind::Money => spend.money_usd.map(|usd| usd.to_string()),
        };
        let spent = spent.as_deref().unwrap_or("what it cost so far");
        format!("{} N, with N above {spent}", budget.flag())
    });
    let mut options = options.collect::<Vec<_>>().join(", or ");
    if budgets.len() > 1 {
        options.push_str(", for the budget that was used up");
    }
    let mut text = format!(
        "To go on: talaria workflow resume{} {} {options}. N is for the whole run, and finished agents are not paid for again.\n",
        runs_dir_flag(dir.and_then(|dir| dir.parent())),
        safe(run_id)
    );
    let board = dir.map(|dir| dir.join(talaria_workflow::swarm::board::FILE));
    if let Some(board) = board.filter(|board| board.is_file()) {
        text.push_str(&format!(
            "What its swarm found so far is in {}\n",
            safe(&board.to_string_lossy())
        ));
    }
    text
}
/// What a swarm that did not get done found, for a person: its answer so far and what is open.
fn answer_so_far(result: &Value) -> Option<String> {
    let (status, questions) = (result["status"].as_str()?, result["questions"].as_array()?);
    if !matches!(status, "paused" | "stuck") {
        return None;
    }
    let mut text = match result["answer"].as_str()?.trim() {
        "" => "The swarm has no answer yet.\n".to_owned(),
        answer => format!("The answer so far:\n{}\n", safe_multiline(answer)),
    };
    let mut list = |title: &str, items: Vec<&str>| {
        if !items.is_empty() {
            text.push_str(title);
            for item in items {
                text.push_str(&format!("\n- {}", safe(item)));
            }
            text.push('\n');
        }
    };
    let open = questions.iter().filter(|q| q["open"] == true);
    list(
        "Questions still open:",
        open.filter_map(|q| q["text"].as_str()).collect(),
    );
    let pieces = result["pieces"].as_array().into_iter().flatten();
    let never = pieces.filter(|p| p["outcome"].is_null());
    list(
        "Pieces without a result:",
        never.filter_map(|p| p["title"].as_str()).collect(),
    );
    if status == "stuck" && result["reason"].as_str().is_some_and(is_out_of_turns) {
        let how = after_the_last_turn(result["branch"].as_str());
        text.push_str(&format!("{}\n", safe(&how)));
    }
    Some(text)
}
/// The script's own `status` word, made safe and short for one line.
fn script_status(status: &str) -> String {
    short(status, 30)
}
/// `text` made safe, cut to `limit` characters with `...` when longer.
fn short(text: &str, limit: usize) -> String {
    let text = safe(text);
    if text.chars().count() > limit {
        format!("{}...", text.chars().take(limit).collect::<String>())
    } else {
        text
    }
}
/// How many phases that did not start are named on one line; the rest are counted.
const PHASES_NAMED: usize = 3;
/// The phases that did not start, named (the first few, each cut short), or counted when the
/// names are not known.
fn phases_not_started(attention: &runner::RunAttention) -> Option<String> {
    let n = attention.phases_not_started;
    if n == 0 {
        return None;
    }
    let names = &attention.phases_not_started_names;
    if names.is_empty() {
        return Some(format!(
            "{n} phase{} not started",
            if n == 1 { "" } else { "s" }
        ));
    }
    let mut listed: Vec<String> = names
        .iter()
        .take(PHASES_NAMED)
        .map(|name| short(name, 20))
        .collect();
    let rest = (n as usize).saturating_sub(listed.len());
    if rest > 0 {
        listed.push(format!("and {rest} more"));
    }
    Some(format!("phases not started: {}", listed.join(", ")))
}
/// What the script itself reported, stated neutrally: its own `status` word and the declared
/// phases that did not start. Neither is a problem by itself (a review with no findings can
/// end after its first phase), so they stay out of the attention sentence.
fn script_sentence(attention: &runner::RunAttention) -> String {
    let mut parts = Vec::new();
    if let Some(status) = &attention.script_status {
        parts.push(format!("Script status \"{}\"", script_status(status)));
    }
    if let Some(phases) = phases_not_started(attention) {
        parts.push(if parts.is_empty() {
            let mut chars = phases.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().chain(chars).collect())
                .unwrap_or_default()
        } else {
            phases
        });
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" {}.", parts.join("; "))
    }
}
/// The problems a finished run left, as one short sentence for the closing line, or nothing:
/// agents that failed, were cut short or left uncommitted edits. The most important come last,
/// nearest the end a reader that keeps only the tail still sees.
fn attention_sentence(attention: &runner::RunAttention) -> String {
    let agents = |n: u32| format!("{n} agent{}", if n == 1 { "" } else { "s" });
    let mut parts = Vec::new();
    let saved = match attention.saved_branches {
        0 => String::new(),
        n => format!(" ({n} saved to a branch)"),
    };
    if attention.uncommitted_edits > 0 {
        parts.push(format!(
            "{} left uncommitted edits{saved}",
            agents(attention.uncommitted_edits)
        ));
    } else if !saved.is_empty() {
        parts.push(format!("uncommitted work{saved}"));
    }
    if attention.cut_short_agents > 0 {
        parts.push(format!("{} cut short", agents(attention.cut_short_agents)));
    }
    if !attention.guardrail_halts.is_empty() {
        parts.push(format!(
            "{} stopped making progress",
            agents(attention.guardrail_halts.len() as u32)
        ));
    }
    if attention.failed_agents > 0 {
        parts.push(format!("{} failed", agents(attention.failed_agents)));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" Attention: {}.", parts.join("; "))
    }
}
/// Compact marks for a `workflow list` text row, or nothing when there is nothing to say: the
/// problem counts first, then what the script itself reported, stated neutrally.
fn attention_marks(attention: &runner::RunAttention) -> String {
    let mut marks = String::new();
    for (count, word) in [
        (attention.failed_agents, "failed"),
        (attention.cut_short_agents, "cut short"),
        (attention.uncommitted_edits, "uncommitted edits"),
        (attention.saved_branches, "saved branches"),
    ] {
        if count > 0 {
            marks.push_str(&format!("  {word} {count}"));
        }
    }
    if let Some(status) = &attention.script_status {
        marks.push_str(&format!("  script status \"{}\"", script_status(status)));
    }
    if let Some(phases) = phases_not_started(attention) {
        marks.push_str(&format!("  {phases}"));
    }
    marks
}
/// The commit and tree state this binary was built from, as the build script recorded them.
fn build_stamp() -> talaria_workflow::journal::BuildStamp {
    talaria_workflow::journal::BuildStamp {
        talaria_commit: env!("TALARIA_BUILD_COMMIT").into(),
        talaria_tree: env!("TALARIA_BUILD_TREE").into(),
    }
}

pub async fn run(args: WorkflowArgs) -> u8 {
    match args.command {
        WorkflowCommand::Skill(args) => crate::workflow_skill::execute(args).await,
        WorkflowCommand::Roster(args) => crate::workflow_roster::execute(args).await,
        WorkflowCommand::List(args) => {
            let dir = match absolute(runner::runs_dir(args.runs_dir.as_deref())) {
                Ok(dir) => dir,
                Err(e) => return fail(e, 1),
            };
            if let Err(e) = fs::read_dir(&dir)
                && e.kind() != io::ErrorKind::NotFound
            {
                return fail(
                    format!("cannot read runs directory {}: {e}", dir.display()),
                    1,
                );
            }
            let mut runs = runner::discover_runs(&dir);
            runs.truncate(args.limit.try_into().unwrap_or(usize::MAX));
            let text = if runs.is_empty() && !args.json && args.limit > 0 {
                "No workflow runs found.\n".into()
            } else {
                render_list(&runs, args.json)
            };
            if let Err(e) = io::stdout().write_all(text.as_bytes()) {
                return fail(e, 1);
            }
            0
        }
        WorkflowCommand::Stop(args) => {
            let runs = runner::runs_dir(args.runs_dir.as_deref());
            let dir = match runner::find_run(&runs, &args.target) {
                Ok(dir) => dir,
                Err(e) => return fail(e, 2),
            };
            let id = dir.file_name().unwrap_or_default().to_string_lossy();
            match runner::request_stop(&runs, &args.target, Duration::from_secs(args.timeout)) {
                StopExit::Stopped => {
                    println!("stopped {}", safe(&id));
                    0
                }
                StopExit::AlreadyFinished { outcome } => {
                    println!("already finished ({})", safe(&outcome));
                    0
                }
                StopExit::Unconfirmed => {
                    println!(
                        "stop requested; run {} is still finishing — stop not confirmed",
                        safe(&id)
                    );
                    1
                }
                StopExit::UnknownId => fail(
                    format!(
                        "unknown run '{}' (searched {})",
                        args.target,
                        runs.display()
                    ),
                    2,
                ),
            }
        }
        WorkflowCommand::Pause(args) => gate_command(args, true),
        WorkflowCommand::Unpause(args) => gate_command(args, false),
        WorkflowCommand::Resolve(args) => {
            let resolution = match args.resolution {
                ResolutionArg::Fail => Resolution::Fail,
                ResolutionArg::Rerun => Resolution::Rerun,
                ResolutionArg::Abort => Resolution::Abort,
                ResolutionArg::UseReply => Resolution::UseReply,
                ResolutionArg::Accept => Resolution::Accept,
            };
            match runner::answer_parked(
                &runner::runs_dir(args.runs_dir.as_deref()),
                &args.target,
                &args.key,
                args.attempt,
                args.episode,
                resolution,
            ) {
                Ok(()) => 0,
                Err(runner::AnswerError::Target(e)) => fail(e, 2),
                Err(
                    e @ (runner::AnswerError::NotStopped { .. }
                    | runner::AnswerError::NothingToAccept { .. }),
                ) => fail(e, 2),
                Err(e) => fail(e, 1),
            }
        }
        WorkflowCommand::Note(args) => note_command(&args),
        WorkflowCommand::Raise(args) => raise_command(&args),
        WorkflowCommand::AddModel(args) => add_model_command(&args).await,
        WorkflowCommand::Step(args) => step_command(&args),
        WorkflowCommand::StopPiece(args) => stop_piece_command(&args),
        WorkflowCommand::Restart(args) => restart_command(args),
        WorkflowCommand::Result(args) => result_command(args),
        WorkflowCommand::PostReview(args) => crate::workflow_post_review::execute(args).await,
        WorkflowCommand::RecoverReport {
            target,
            agent,
            file,
            runs_dir,
        } => {
            match runner::evidence::associate(
                &runner::runs_dir(runs_dir.as_deref()),
                &target,
                &agent,
                &file,
            ) {
                Ok(saved) => print(&format!(
                    "Saved validated report {} for {} ({} bytes). The worker remains failed.\n",
                    safe(&saved.report.path),
                    safe(&agent),
                    saved.report.bytes
                )),
                Err(e) => agent_error(e),
            }
        }
        WorkflowCommand::Resume(args) => {
            let runs = runner::runs_dir(args.runs_dir.as_deref());
            let join = runner::find_run(&runs, &args.target).ok();
            if let Some(why) = join.and_then(|dir| crate::workflow_join::at_work(&dir)) {
                return fail(why, 1);
            }
            let mut renderer = Renderer::new(args.json);
            let req = ResumeRequest {
                target: args.target,
                script: args.script,
                staffing: args.staffing,
                cwd: args.cwd,
                budget_tokens: args.budget_tokens,
                budget_usd: args.budget_usd,
                record: args.record,
                settle_bound: Duration::from_secs(30),
                receipt_poll: Duration::from_millis(250),
                runs_dir: runs,
                workflows_dir: runner::workflows_dir(args.workflows_dir.as_deref()),
                json: args.json,
            };
            let exit = runner::run_resume(req, &mut |event| renderer.emit(event)).await;
            if renderer.failed { 1 } else { exit_code(exit) }
        }
        WorkflowCommand::Run(run) => run_command(*run, args.local).await,
        WorkflowCommand::Builtins(args) => builtins::execute(args),
        WorkflowCommand::Compile(args) => compile_command::execute(args).await,
        WorkflowCommand::Check(args) => crate::workflow_check::execute(args).await,
        WorkflowCommand::Worktrees(args) => crate::workflow_worktrees::execute(args),
        WorkflowCommand::Join(args) => crate::workflow_join::execute(args).await,
        WorkflowCommand::Lessons(args) => crate::workflow_lessons::execute(args),
    }
}
fn agent_error(e: runner::agents::AgentError) -> u8 {
    use runner::agents::AgentError;
    let code = match e {
        AgentError::Journal(_) | AgentError::Io(_) => 1,
        _ => 2,
    };
    fail(e, code)
}
/// Written out at once: a question that has no line break after it must be there before the answer.
pub(crate) fn print(text: &str) -> u8 {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => 0,
        Err(e) => fail(e, 1),
    }
}
pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or_default()
}
/// What `workflow pause` or `workflow unpause` says about the gate it left.
fn gate_text(change: &GateChange, flag: &str) -> String {
    let id = safe(&change.run_id);
    let unpause = format!("talaria workflow unpause{flag} {id}");
    let mut text = match (change.gate, change.changed) {
        (GateState::Paused, true) => format!(
            "paused run {id}: agent turns that already started will finish, and no new turn starts until {unpause}"
        ),
        (GateState::Paused, false) => {
            format!("run {id} is already paused; {unpause} lets new agent turns start")
        }
        (GateState::Open, true) => format!("unpaused run {id}: new agent turns can start again"),
        // A request reports the gate as paused or open, never as unknown.
        (GateState::Open | GateState::Unknown, false) | (GateState::Unknown, true) => {
            format!("run {id} was not paused; new agent turns can start")
        }
    };
    if change.status == runner::RunStatus::Starting && change.gate == GateState::Paused {
        text.push_str(". The run is still starting; its runner holds its first turn too");
    }
    text.push('\n');
    text
}
/// The runs directory flag that makes a later command find the run of `change` by its id. It
/// comes from where the run's folder is, which is not the configured runs directory when the
/// run was named by a path.
fn runs_flag_of(change: &GateChange) -> String {
    runs_dir_flag(change.run_dir.parent())
}
fn gate_json(change: &GateChange) -> Value {
    json!({
        "run_id": change.run_id,
        "status": change.status,
        "gate": change.gate,
        "changed": change.changed,
    })
}
fn gate_command(args: GateArgs, pause: bool) -> u8 {
    let runs = runner::runs_dir(args.runs_dir.as_deref());
    let result = if pause {
        request_pause(&runs, &args.target, now_ms())
    } else {
        request_unpause(&runs, &args.target)
    };
    match result {
        Ok(change) if args.json => print(&format!("{}\n", gate_json(&change))),
        Ok(change) => print(&gate_text(&change, &runs_flag_of(&change))),
        Err(
            e @ GateError::Target(
                runner::FindError::UnknownId { .. } | runner::FindError::NotAFolder { .. },
            ),
        ) => fail(e, 2),
        Err(e) => fail(e, 1),
    }
}
/// How long the command waits for the runner, which looks once a second.
const NOTE_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

fn note_command(args: &NoteArgs) -> u8 {
    use runner::{NoteError, Taken};
    let runs = runner::runs_dir(args.runs_dir.as_deref());
    let left = match runner::leave_note(&runs, &args.target, &args.to, &args.text) {
        Ok(left) => left,
        Err(e @ (NoteError::Target(_) | NoteError::Unusable(_))) => return fail(e, 2),
        Err(e) => return fail(e, 1),
    };
    let taken = match left.wait(NOTE_WAIT) {
        Ok(taken) => taken,
        Err(e) => return fail(e, 1),
    };
    let (state, says) = match &taken {
        Taken::Yes => ("taken", left.reading.when.clone()),
        Taken::NotYet => (
            "waiting",
            format!("The run has not taken it yet. {}", left.reading.when),
        ),
        Taken::NoRunner => (
            "waiting",
            "Nobody works on this run now. The note stays there, and the next resume takes it."
                .into(),
        ),
        Taken::No(why) => ("refused", why.clone()),
    };
    let mut says = says;
    if left.reading.is_unsure && taken != Taken::NoRunner && !matches!(taken, Taken::No(_)) {
        says.push_str(" To be sure, write to the coordinator.");
    }
    if args.json {
        let line = json!({
            "event": "note",
            "id": left.note.id,
            "to": left.note.to,
            "state": state,
            "says": says,
        });
        let printed = print(&format!("{line}\n"));
        return if state == "refused" { 1 } else { printed };
    }
    if state == "refused" {
        return fail(says, 1);
    }
    print(&format!("{}\n", safe(&says)))
}
/// Ask in the terminal, if there is one.
fn asked(question: &str) -> Option<bool> {
    use std::io::{BufRead as _, IsTerminal as _};
    if !std::io::stdin().is_terminal() || print(&format!("{question} [y/N] ")) != 0 {
        return None;
    }
    let mut answer = String::new();
    let read = std::io::stdin().lock().read_line(&mut answer);
    let answer = answer.trim().to_ascii_lowercase();
    Some(read.is_ok() && matches!(answer.as_str(), "y" | "yes"))
}
/// What the person approves, in plain words.
fn offer_text(offer: &runner::Offer) -> String {
    let after = offer.now.with(&offer.to);
    let mut text = format!("Now: {}\nNew: {}\n", offer.now.words(), after.words());
    let price = offer.extra.words(after.usd);
    if !price.is_empty() {
        text.push_str(&format!("{price}\n"));
    }
    text.push_str(&format!("Revision: {}\n", offer.revision));
    text
}
fn raise_command(args: &RaiseArgs) -> u8 {
    use runner::{NoteError, Taken};
    let runs = runner::runs_dir(args.runs_dir.as_deref());
    let to = Limits {
        tokens: args.tokens,
        usd: args.usd,
        turns: args.turns,
    };
    if to.is_empty() {
        return fail("give at least one of --tokens, --usd and --turns", 2);
    }
    let dir = match runner::find_run(&runs, &args.target) {
        Ok(dir) => dir,
        Err(e) => return fail(e, 2),
    };
    let offer = match runner::offer_raise(&dir, to) {
        Ok(offer) => offer,
        Err(e @ NoteError::Target(_)) => return fail(e, 2),
        Err(e) => return fail(e, 1),
    };
    let said = |state: &str, says: &str| {
        let line = json!({
            "event": "raise",
            "state": state,
            "now": offer.now,
            "to": offer.now.with(&offer.to),
            "about_usd": offer.extra.about_usd,
            "unpriced": offer.extra.unpriced,
            "charter_revision": offer.revision,
            "says": says,
        });
        print(&format!("{line}\n"))
    };
    let is_approved = match &args.charter_revision {
        Some(revision) if *revision == offer.revision => true,
        Some(_) => {
            let text = offer_text(&offer);
            let why =
                "the limits or the charter are not what this revision names. Nothing was raised";
            return outdated(why, &text);
        }
        None if args.json => false,
        None => match asked(&format!("{}Raise the limits?", offer_text(&offer))) {
            Some(true) => true,
            Some(false) => return fail("Nothing was raised.", 2),
            None => false,
        },
    };
    if !is_approved {
        let way = "Nothing is raised yet. To raise the limits, run the command again with --charter-revision and this revision.";
        if args.json {
            said("not_approved", way);
        } else {
            print(&format!("{}{way}\n", offer_text(&offer)));
        }
        return 2;
    }
    let taken = match offer.accept() {
        Ok(left) => left.wait(NOTE_WAIT),
        Err(e) => return fail(e, 1),
    };
    let after = offer.now.with(&offer.to).words();
    let resume = "The new limits count from the next resume: talaria workflow resume";
    let resume = format!(
        "{resume}{} {}",
        runs_dir_flag(dir.parent()),
        safe(&args.target)
    );
    let (state, says) = match taken {
        Ok(Taken::Yes) => ("raised", format!("The limits are {after} now.")),
        Ok(Taken::NotYet) => (
            "waiting",
            format!("The run has not taken it yet. If it is stopping for its budget: {resume}"),
        ),
        Ok(Taken::NoRunner) => ("waiting", format!("Nobody works on this run now. {resume}")),
        Ok(Taken::No(why)) => ("refused", why),
        Err(e) => return fail(e, 1),
    };
    if args.json {
        let printed = said(state, &says);
        return if state == "refused" { 1 } else { printed };
    }
    if state == "refused" {
        return fail(says, 1);
    }
    print(&format!("{}\n", safe(&says)))
}
/// The command that lets a role of this run use one more model, still without the model.
fn add_model_line(dir: &Path) -> String {
    format!(
        "talaria workflow add-model {}{} --model NAME --provider NAME --effort LEVEL",
        safe(&dir.file_name().unwrap_or_default().to_string_lossy()),
        runs_dir_flag(dir.parent()),
    )
}
async fn add_model_command(args: &AddModelArgs) -> u8 {
    use runner::{NoteError, Taken};
    use talaria_workflow::swarm::{added::NewModel, charter::Who};
    let runs = runner::runs_dir(args.runs_dir.as_deref());
    let dir = match runner::find_run(&runs, &args.target) {
        Ok(dir) => dir,
        Err(e) => return fail(e, 2),
    };
    let new = NewModel {
        role: match args.role {
            RoleArg::Workers => Who::Worker,
            RoleArg::Coordinator => Who::Coordinator,
            RoleArg::Verifier => Who::Verifier,
        },
        step: args.step,
        model: args.model.clone(),
        provider: args.provider.clone(),
        effort: args.effort,
    };
    let services = match runner::services_for(&dir) {
        Ok(services) => services,
        Err(e) => return fail(e, 1),
    };
    let offer = match runner::offer_model(&services, &dir, &new).await {
        Ok(offer) => offer,
        Err(e @ NoteError::Target(_)) => return fail(e, 2),
        Err(e) => return fail(safe(&e.to_string()), 1),
    };
    let mut means: Vec<String> = offer.lines.iter().map(|line| safe(line)).collect();
    let asks = means.remove(0);
    let means = means.join("\n");
    let revision = format!("Revision: {}", offer.revision());
    let said = |state: &str, says: &str| {
        let line = json!({
            "event": "add_model",
            "state": state,
            "role": offer.addition.role,
            "step": offer.addition.step,
            "model": offer.addition.model,
            "provider": offer.addition.provider,
            "effort": offer.addition.effort,
            "price": offer.addition.price,
            "question": offer.lines,
            "charter_revision": offer.revision(),
            "says": says,
        });
        print(&format!("{line}\n"))
    };
    let is_approved = match &args.charter_revision {
        Some(approved) if approved == offer.revision() => true,
        Some(_) => {
            let why = "the charter, the limits or the price are not what this revision names. Nothing was added";
            return outdated(why, &format!("{asks}\n{means}\n{revision}"));
        }
        None if args.json => false,
        // The question itself comes last, right before the answer.
        None => match asked(&format!("{means}\n{revision}\n{asks}")) {
            Some(true) => true,
            Some(false) => return fail("Nothing was added.", 2),
            None => false,
        },
    };
    if !is_approved {
        let way = "Nothing is added yet. To add the model, run the command again with --charter-revision and this revision.";
        if args.json {
            said("not_approved", way);
        } else {
            print(&format!("{asks}\n{means}\n{revision}\n{way}\n"));
        }
        return 2;
    }
    let left = runner::add_model(&services, &dir, &new, offer.revision()).await;
    let taken = match left.map(|left| left.wait(NOTE_WAIT)) {
        Ok(Ok(taken)) => taken,
        Ok(Err(e)) => return fail(e, 1),
        Err(e) => return fail(safe(&e.to_string()), 1),
    };
    let resume = format!(
        "The new model counts from the next resume: talaria workflow resume{} {}",
        runs_dir_flag(dir.parent()),
        safe(&args.target)
    );
    let whom = offer.addition.role.named();
    let (state, says) = match taken {
        Taken::Yes => (
            "added",
            format!("The {whom} can use {} now.", offer.addition.route().named()),
        ),
        Taken::NotYet => (
            "waiting",
            format!("The run has not taken it yet. If it is stopping for its budget: {resume}"),
        ),
        Taken::NoRunner => ("waiting", format!("Nobody works on this run now. {resume}")),
        Taken::No(why) => ("refused", why),
    };
    if args.json {
        let printed = said(state, &says);
        return if state == "refused" { 1 } else { printed };
    }
    if state == "refused" {
        return fail(says, 1);
    }
    print(&format!("{}\n", safe(&says)))
}
fn step_command(args: &StepArgs) -> u8 {
    use runner::{NoteError, Taken};
    let runs = runner::runs_dir(args.runs_dir.as_deref());
    let dir = match runner::find_run(&runs, &args.target) {
        Ok(dir) => dir,
        Err(e) => return fail(e, 2),
    };
    let offer = match runner::offer_shift(&dir, &args.piece, args.step) {
        Ok(offer) => offer,
        Err(e @ NoteError::Target(_)) => return fail(e, 2),
        Err(e) => return fail(e, 1),
    };
    let question = safe(&offer.question);
    let revision = format!("Revision: {}", offer.revision);
    let said = |state: &str, says: &str| {
        let line = json!({
            "event": "step",
            "piece": offer.piece,
            "state": state,
            "now": offer.now,
            "to": offer.step,
            "charter_revision": offer.revision,
            "says": says,
        });
        print(&format!("{line}\n"))
    };
    let is_approved = match &args.charter_revision {
        Some(approved) if *approved == offer.revision => true,
        Some(_) => {
            let why = "the piece or the charter is not what this revision names. Nothing was moved";
            return outdated(why, &format!("{question}\n{revision}"));
        }
        None if args.json => false,
        None => match asked(&question) {
            Some(true) => true,
            Some(false) => return fail("Nothing was moved.", 2),
            None => false,
        },
    };
    if !is_approved {
        let way = "Nothing is moved yet. To move the piece, run the command again with --charter-revision and this revision.";
        if args.json {
            said("not_approved", &offer.question);
        } else {
            print(&format!("{question}\n{revision}\n{way}\n"));
        }
        return 2;
    }
    let left = runner::shift_piece(&dir, &offer.piece, offer.step, &offer.revision);
    let taken = match left.map(|left| left.wait(NOTE_WAIT)) {
        Ok(Ok(taken)) => taken,
        Ok(Err(e)) => return fail(e, 1),
        Err(e) => return fail(e, 1),
    };
    let (piece, step) = (&offer.piece, offer.step);
    let (state, says) = match taken {
        Taken::Yes => (
            "moved",
            format!("The next turn of the piece {piece} is on step {step}."),
        ),
        Taken::NotYet => (
            "waiting",
            "The run has not taken it yet, and will.".to_owned(),
        ),
        Taken::NoRunner => (
            "waiting",
            format!("Nobody works on this run now. The piece {piece} is moved when it goes on."),
        ),
        Taken::No(why) => ("refused", why),
    };
    if args.json {
        let printed = said(state, &says);
        return if state == "refused" { 1 } else { printed };
    }
    if state == "refused" {
        return fail(says, 1);
    }
    print(&format!("{}\n", safe(&says)))
}
/// How long the command waits for the turn of a piece to end.
const STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(20);

fn stop_piece_command(args: &StopPieceArgs) -> u8 {
    use runner::PieceStop;
    let runs = runner::runs_dir(args.runs_dir.as_deref());
    let dir = match runner::find_run(&runs, &args.target) {
        Ok(dir) => dir,
        Err(e) => return fail(e, 2),
    };
    let left = match runner::stop_piece(&dir, &args.piece) {
        Ok(left) => left,
        Err(e) => return fail(e, 1),
    };
    let ended = match left.wait(STOP_WAIT) {
        Ok(ended) => ended,
        Err(e) => return fail(e, 1),
    };
    let piece = &args.piece;
    let mut branch = None;
    let (state, says) = match ended {
        PieceStop::Ended { saved_branch } => {
            let kept = match &saved_branch {
                Some(name) => format!(" What it had not committed is on branch {name}."),
                None => String::new(),
            };
            branch = saved_branch;
            ("stopped", format!("The piece {piece} is stopped.{kept}"))
        }
        PieceStop::WasFirst => (
            "ended_first",
            format!(
                "The piece {piece} ended by itself before the stop reached it, and its result counts."
            ),
        ),
        PieceStop::Stopping => (
            "stopping",
            format!("The piece {piece} is being stopped, and its turn has not ended yet."),
        ),
        PieceStop::Waits { has_runner: true } => (
            "waiting",
            "The run has not taken it yet, and will.".to_owned(),
        ),
        PieceStop::Waits { has_runner: false } => (
            "waiting",
            format!("Nobody works on this run now. The piece {piece} is stopped when it goes on."),
        ),
        PieceStop::Refused(why) => ("refused", why),
    };
    if args.json {
        let line = json!({
            "event": "stop_piece",
            "piece": piece,
            "state": state,
            "saved_branch": branch,
            "says": says,
        });
        let printed = print(&format!("{line}\n"));
        return if state == "refused" { 1 } else { printed };
    }
    if state == "refused" {
        return fail(says, 1);
    }
    print(&format!("{}\n", safe(&says)))
}
fn restart_command(args: RestartArgs) -> u8 {
    use runner::agents::{RestartTarget, request_restart};
    let runs = runner::runs_dir(args.runs_dir.as_deref());
    let which = match args.agent {
        Some(agent) => RestartTarget::Agent(agent),
        None => RestartTarget::AllFailed,
    };
    let report = match request_restart(&runs, &args.target, &which) {
        Ok(report) => report,
        Err(e) => return agent_error(e),
    };
    let flag = runs_dir_flag(absolute(runs).ok().as_deref());
    let next = format!("talaria workflow resume{flag} {}", safe(&report.run_id));
    if args.json {
        let line = json!({
            "event": "restart_requested",
            "run_id": report.run_id,
            "requested": report.requested,
            "also_run_again": report.also_run_again,
            "next": next,
        });
        return print(&format!("{line}\n"));
    }
    let mut text = String::new();
    for agent in &report.requested {
        text.push_str(&format!(
            "{} for agent {} (key {})\n",
            if agent.written {
                "restart requested"
            } else {
                "restart already requested"
            },
            safe(&agent.label),
            safe(&agent.key)
        ));
    }
    if !report.also_run_again.is_empty() {
        text.push_str(&format!(
            "note: the resume also runs these failed agents again when the script reaches them: {}\n",
            report
                .also_run_again
                .iter()
                .map(|l| safe(l))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    text.push_str(&format!("finished agents stay kept. Next: {next}\n"));
    print(&text)
}
/// Wait as long as the run in `path` is active. Nothing is started or changed.
fn wait_for_end(path: &Path) {
    let is_active = || runner::runs::summarize_run(path).status.is_active();
    // A run that is about to start has a moment in which no process holds it.
    while is_active() || {
        std::thread::sleep(RESULT_POLL);
        is_active()
    } {
        std::thread::sleep(RESULT_POLL);
    }
}
fn result_command(args: ResultArgs) -> u8 {
    let runs = runner::runs_dir(args.runs_dir.as_deref());
    // An unknown run is said below.
    if args.wait
        && let Ok(path) = runner::runs::find_run(&runs, &args.target)
    {
        wait_for_end(&path);
    }
    let Some(agent) = &args.agent else {
        // The run's result, printed by the same renderer a resume replay uses.
        let mut renderer = Renderer::new(args.json);
        renderer.single_document = args.json;
        let exit = runner::replay_result(&runs, &args.target, &mut |event| renderer.emit(event));
        return if renderer.failed { 1 } else { exit_code(exit) };
    };
    let result = match runner::agents::agent_result(&runs, &args.target, agent) {
        Ok(result) => result,
        Err(e) => return agent_error(e),
    };
    let kept = result.value.is_some();
    let code = if kept { 0 } else { 1 };
    if args.json {
        let mut line = serde_json::to_value(&result).unwrap_or(Value::Null);
        if let Some(object) = line.as_object_mut() {
            object.insert("event".into(), json!("agent_result"));
        }
        return match print(&format!("{line}\n")) {
            0 => code,
            failed => failed,
        };
    }
    let text = match &result.value {
        Some(value) => format!(
            "{}{}\n",
            result
                .cut_short
                .as_ref()
                .map(|c| format!(
                    "agent {}: {}; its reply was kept\n",
                    safe(&result.label),
                    safe(c)
                ))
                .unwrap_or_default(),
            safe_multiline(&serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".into()),)
        ),
        None => format!(
            "agent {} is {} and has no kept value{}\n",
            safe(&result.label),
            result.state,
            result
                .reason
                .as_ref()
                .map(|r| format!(": {}", safe(r)))
                .unwrap_or_default()
        ),
    };
    let mut description = String::new();
    if let Some(report) = &result.recovered_report {
        description.push_str(&format!(
            "Agent {} failed: {}. Saved report: {}\n",
            safe(&result.label),
            safe(result.reason.as_deref().unwrap_or("reply unavailable")),
            safe(&report.path)
        ));
    }
    if let Some(warning) = &result.guardrail_halt {
        description.push_str(&format!("Warning: {}\n", safe(warning)));
    }
    description.push_str(&text);
    match print(&description) {
        0 => code,
        failed => failed,
    }
}
/// Start the local detached review whose full revisions, routes and budget were confirmed.
/// Return the run folder so the session can watch its result without owning the runner.
pub async fn launch_second_opinion(
    cwd: PathBuf,
    profile: String,
    base: String,
    head: String,
    table: talaria_workflow::staffing::StaffingTable,
    budget_tokens: u64,
) -> Result<PathBuf, String> {
    let prepare = async move || {
        let req = RunRequest {
            args: json!({"base": base, "head": head}),
            budget_tokens: Some(budget_tokens),
            on_unknown: OnUnknown::Fail,
            ..confirmed_request("review-branch.js".into(), cwd, profile)?
        };
        execute::prepare_second_opinion(&req, table, None, &mut |_| {})
            .await
            .map_err(|exit| exit.problems.join(" · "))
    };
    let started = launch_detached("/second-opinion", prepare, Vec::new()).await;
    match started {
        Ok((run, _)) => Ok(run),
        Err(NotLaunched::Refused(error) | NotLaunched::Failed(error)) => Err(error),
    }
}

/// Start the detached run of a plan that a person's yes for the session covers.
pub async fn launch_plan(launch: PlanLaunch) -> PlanRun {
    let most = crate::workflow_charter::staffing(None);
    let most = most.and_then(|table| table.budget.tokens);
    let tokens = most.map_or(launch.tokens, |most| most.min(launch.tokens));
    let (tell, told) = std::sync::mpsc::channel();
    let prepare = async move || {
        let (plan, revision) = talaria_workflow::hivecode_plan::read(&launch.file)?;
        if revision != launch.revision {
            return Err("its file changed after it was read.".to_owned());
        }
        let mut req = confirmed_request(launch.file, launch.folder, launch.owner.profile)?;
        // The agent can have started it itself, in the turn in which it wrote it.
        let _start = begin_alone(&req.runs_dir, OTHER_STARTS)
            .await
            .ok_or("another plan is being started, and it takes long.")?;
        let earlier = plan_runs(&req.runs_dir, &plan).into_iter();
        // A person who approves this very plan may want it once more, when the first one is over.
        let mut earlier = earlier.filter(|run| !launch.is_approved || run.status.is_active());
        if let Some(run) = earlier.next() {
            return Err(is_there_already(&run));
        }
        req.budget_tokens = Some(tokens);
        req.approved_plan = Some(Box::new(plan));
        req.session_model = launch.session_model;
        let hear = &mut |event: &RunnerEvent| {
            if let RunnerEvent::Diagnostic { text } = event {
                let _ = tell.send(text.clone());
            }
        };
        let prepared = execute::prepare_under_session_yes(&req, &revision, None, hear).await;
        prepared.map_err(|exit| exit.problems.join("\n"))
    };
    let child = ["--local", "--budget-tokens", &tokens.to_string()].map(str::to_owned);
    let started = launch_detached("the plan", prepare, child.into()).await;
    let mut warnings: Vec<String> = told.try_iter().collect();
    // The limit says what it may cost.
    warnings.retain(|line| !line.starts_with(runner::ESTIMATED_COST));
    match started {
        Ok((run, trouble)) => {
            warnings.extend(trouble);
            PlanRun {
                run: Ok(run),
                tokens,
                warnings,
            }
        }
        Err(NotLaunched::Refused(error) | NotLaunched::Failed(error)) => PlanRun::refused(error),
    }
}

/// How long the start of a plan waits for other starts of plans to get their folder.
const OTHER_STARTS: Duration = Duration::from_secs(20);

fn is_there_already(run: &EarlierRun) -> String {
    let mut text = format!("a run of this plan is there already: {}.", run.run_id);
    if !run.is_under_yes {
        text += " Talaria did not start it, so your yes does not cover it.";
    }
    if run.tokens.is_none() {
        text += " It has no token limit.";
    }
    if run.status.is_active() {
        text += " /workflows opens it, and Shift+X stops it there.";
    }
    text
}

/// Start the detached run of a charter that was approved on the screen, or that a person's yes
/// for the session covers.
pub async fn launch_swarm(launch: Launch) -> Launched {
    let tokens = launch.charter.tokens;
    let because = |text| Refusal { row: None, text };
    let (tell, told) = std::sync::mpsc::channel();
    let prepare = async move || {
        let request = confirmed_request(launch.file, launch.folder, launch.profile);
        let req = RunRequest {
            budget_tokens: Some(tokens),
            approved_charter: Some(Box::new(launch.charter)),
            approved_commit: Some(launch.commit),
            ..request.map_err(|error| (0, vec![because(error)]))?
        };
        let hear = &mut |event: &RunnerEvent| {
            if let RunnerEvent::Diagnostic { text } = event {
                let _ = tell.send(text.clone());
            }
        };
        let revision = req.approved_charter.as_ref().map(|it| it.revision.clone());
        let prepared = match revision.filter(|_| launch.is_under_session) {
            Some(revision) => execute::prepare_under_session_yes(&req, &revision, None, hear).await,
            None => execute::prepare_new_from(&req, None, None, hear).await,
        };
        prepared.map_err(|mut exit| {
            if exit.refused.is_empty() {
                let problems = exit.problems.split_off(exit.warnings);
                exit.refused = problems.into_iter().map(because).collect();
            }
            (exit.warnings, exit.refused)
        })
    };
    let child = ["--local", "--budget-tokens", &tokens.to_string()].map(str::to_owned);
    let started = launch_detached("the swarm", prepare, child.into()).await;
    let mut warnings: Vec<String> = told.try_iter().collect();
    let run = match started {
        Ok((run, trouble)) => {
            warnings.extend(trouble);
            Ok(run)
        }
        Err(NotLaunched::Refused((count, refused))) => {
            warnings.truncate(count);
            Err(refused)
        }
        Err(NotLaunched::Failed(error)) => Err(vec![because(error)]),
    };
    Launched { run, warnings }
}

/// A run in the usual folders, of something that a person confirmed on the screen.
fn confirmed_request(script: PathBuf, cwd: PathBuf, profile: String) -> Result<RunRequest, String> {
    Ok(RunRequest {
        script,
        approved_plan: None,
        approved_charter: None,
        approved_commit: None,
        args: Value::Null,
        profile,
        session_model: None,
        staffing: None,
        cwd,
        budget_tokens: None,
        budget_usd: None,
        on_unknown: OnUnknown::Wait,
        runs_dir: absolute(runner::runs_dir(None)).map_err(|e| e.to_string())?,
        workflows_dir: runner::workflows_dir(None),
        talaria_version: env!("CARGO_PKG_VERSION").into(),
        build: build_stamp(),
        json: false,
        record: None,
        settle_bound: Duration::from_secs(30),
        receipt_poll: Duration::from_millis(250),
    })
}

enum NotLaunched<E> {
    /// The run was not prepared.
    Refused(E),
    Failed(String),
}

/// Start what `prepare` gives as a process of its own, and give the folder of the run with what
/// went wrong after it was started. `name` is what a person started.
async fn launch_detached<E: Send + 'static>(
    name: &'static str,
    prepare: impl AsyncFnOnce() -> Result<execute::PreparedRun, E> + Send + 'static,
    child: Vec<String>,
) -> Result<(PathBuf, Option<String>), NotLaunched<E>> {
    let failed =
        move |error: String| NotLaunched::Failed(format!("could not start {name}: {error}"));
    // Preparation uses a thread-local event callback and synchronous run-directory I/O.
    // Keep both off the terminal's event loop.
    tokio::task::spawn_blocking(move || {
        let executable = std::env::current_exe().map_err(|e| failed(e.to_string()))?;
        let prepared = tokio::runtime::Handle::current()
            .block_on(prepare())
            .map_err(NotLaunched::Refused)?;
        let run = prepared.dir.path().to_owned();
        let (_, trouble) = execute::spawn_detached(prepared, &executable, &child)
            .map_err(|e| failed(e.to_string()))?;
        Ok((run, trouble))
    })
    .await
    .map_err(|e| failed(e.to_string()))?
}

#[cfg(test)]
mod launch_tests {
    use super::*;

    #[tokio::test]
    async fn an_error_names_what_was_to_start() {
        for name in ["the plan", "the swarm", "/second-opinion"] {
            let broken = async || -> Result<execute::PreparedRun, ()> { panic!("on purpose") };
            let started = launch_detached(name, broken, Vec::new()).await;
            let Err(NotLaunched::Failed(error)) = started else {
                panic!("{name} started");
            };
            let start = format!("could not start {name}: ");
            assert!(error.starts_with(&start), "{error}");
        }
    }

    #[test]
    fn a_run_that_the_lead_started_is_told_with_its_limit_and_how_to_stop_it() {
        let mut run = EarlierRun {
            run_id: "R1".into(),
            status: runner::runs::RunStatus::Running,
            tokens: None,
            is_under_yes: false,
        };
        assert_eq!(
            is_there_already(&run),
            "a run of this plan is there already: R1. Talaria did not start it, so your yes does \
             not cover it. It has no token limit. /workflows opens it, and Shift+X stops it there."
        );
        run.is_under_yes = true;
        run.tokens = Some(9);
        run.status = runner::runs::RunStatus::Completed;
        let text = is_there_already(&run);
        assert_eq!(text, "a run of this plan is there already: R1.");
    }

    /// Between the look at a plan and its start somebody can write to the file.
    #[tokio::test]
    async fn a_plan_that_changed_or_is_gone_is_not_started() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("a.plan.json");
        let text = json!({"session_id": "s", "name": "a", "description": "Read", "nodes": [
            {"id": "read", "title": "Read", "prompt": "Read it", "expected_result": "A report",
             "model": "m", "provider": "p", "effort": "low", "toolsets": ["todo"],
             "depends_on": []}]});
        std::fs::write(&file, text.to_string()).unwrap();
        let (plan, revision) = talaria_workflow::hivecode_plan::read(&file).unwrap();
        let launch = |file: &Path, revision: &str| PlanLaunch {
            owner: talaria_core::directory::rows::RowKey {
                profile: "p".into(),
                session_id: "s".into(),
            },
            plan: plan.clone(),
            file: file.to_owned(),
            revision: revision.to_owned(),
            is_approved: true,
            tokens: 500_000,
            folder: home.path().to_owned(),
            session_model: None,
        };
        std::fs::write(&file, format!("{text} ")).unwrap();
        let changed = launch_plan(launch(&file, &revision)).await;
        assert_eq!(
            changed.run,
            Err("its file changed after it was read.".into())
        );
        let gone = launch_plan(launch(&home.path().join("b.plan.json"), &revision)).await;
        assert!(gone.run.is_err());
        // Nothing but the file is there.
        assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 1);
    }
}

async fn run_command(args: RunArgs, local: bool) -> u8 {
    let mut renderer = Renderer::new(args.json && !args.foreground_child);
    if let Some(dir) = args.run_dir {
        let exit = execute::run_child_with_options(
            dir,
            execute::ChildOptions {
                staffing: args.staffing,
                budget_tokens: args.budget_tokens,
                budget_usd: args.budget_usd,
                workflows_dir: args.workflows_dir,
                record: args.record,
                record_append: args.record_append,
            },
            &mut |e| renderer.emit(e),
        )
        .await;
        return if renderer.failed { 1 } else { exit_code(exit) };
    }
    let args_present = args.args.is_some() || args.args_file.is_some();
    let input = match (args.args, args.args_file) {
        (Some(text), _) => serde_json::from_str(&text).map_err(|e| e.to_string()),
        (_, Some(path)) => read_args_file(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string())),
        _ => Ok(Value::Null),
    };
    let input = match input {
        Ok(input) => input,
        Err(e) => return fail(format!("invalid workflow arguments JSON: {e}"), 2),
    };
    let Some(script) = args.script else {
        return fail("a workflow script is required", 2);
    };
    let cwd = match args.cwd.map_or_else(std::env::current_dir, Ok) {
        Ok(cwd) => cwd,
        Err(e) => return fail(e, 2),
    };
    if let Some(warning) = outside_git_warning(&cwd) {
        eprintln!("{}", safe(&warning));
    }
    let runs_dir = match absolute(runner::runs_dir(args.runs_dir.as_deref())) {
        Ok(dir) => dir,
        Err(e) => return fail(e, 2),
    };
    let workflows_dir = match absolute(runner::workflows_dir(args.workflows_dir.as_deref())) {
        Ok(dir) => dir,
        Err(e) => return fail(e, 2),
    };
    let script = match resolve_run_script(&script.to_string_lossy(), &workflows_dir) {
        Ok(path) => path,
        Err((message, code)) => return fail(message, code),
    };
    let charter = if is_charter_path(&script) {
        let revision = args.charter_revision.as_deref();
        match crate::workflow_charter::approved(&script, revision, args.staffing.as_deref()) {
            Ok(charter) => Some(Box::new(charter)),
            Err(problems) => {
                for problem in problems {
                    fail(problem, 2);
                }
                return 2;
            }
        }
    } else if args.charter_revision.is_some() {
        return fail("--charter-revision requires a .charter.json file", 2);
    } else {
        None
    };
    // A charter holds the run's token budget.
    let budget_tokens = charter
        .as_ref()
        .map(|charter| charter.tokens)
        .or(args.budget_tokens);
    let mut extra = Vec::new();
    // The detached child starts a fresh CLI and reads the same default remote.
    if local {
        extra.push("--local".to_owned());
    }
    for (flag, value) in [
        ("--staffing", args.staffing.as_ref()),
        ("--workflows-dir", Some(&workflows_dir)),
        ("--runs-dir", Some(&runs_dir)),
    ] {
        if let Some(value) = value {
            extra.push(flag.to_owned());
            extra.push(value.to_string_lossy().into_owned());
        }
    }
    if let Some(tokens) = budget_tokens {
        extra.extend(["--budget-tokens".into(), tokens.to_string()]);
    }
    if let Some(usd) = args.budget_usd {
        extra.extend(["--budget-usd".into(), usd.to_string()]);
    }
    if let Some(record) = &args.record {
        extra.extend([
            "--record".into(),
            record.to_string_lossy().into_owned(),
            "--record-append".into(),
        ]);
    }
    let req = RunRequest {
        approved_plan: if talaria_workflow::hivecode_plan::is_plan_path(&script) {
            let Some(approved) = args.plan_revision.as_deref() else {
                return fail(
                    "review the plan and supply its --plan-revision before starting",
                    2,
                );
            };
            match talaria_workflow::hivecode_plan::read(&script) {
                Ok((plan, revision)) if approved == revision => Some(Box::new(plan)),
                Ok(_) => {
                    return fail(
                        "this plan changed after approval; review the current revision",
                        2,
                    );
                }
                Err(e) => return fail(e, 2),
            }
        } else if args.from_node.is_some() {
            return fail(
                "--from-node requires a reviewed .plan.json file and --plan-revision",
                2,
            );
        } else if args.plan_revision.is_some() {
            return fail("--plan-revision requires a .plan.json file", 2);
        } else {
            None
        },
        approved_charter: charter,
        // The revision names the file only, so the run takes the commit that is there.
        approved_commit: None,
        script,
        args: input,
        profile: args.profile,
        session_model: args.session_model.zip(args.session_provider),
        staffing: args.staffing,
        cwd,
        budget_tokens,
        budget_usd: args.budget_usd,
        on_unknown: if args.on_unknown == "fail" {
            OnUnknown::Fail
        } else {
            OnUnknown::Wait
        },
        runs_dir,
        workflows_dir,
        talaria_version: env!("CARGO_PKG_VERSION").into(),
        build: build_stamp(),
        json: args.json,
        record: args.record,
        settle_bound: Duration::from_secs(30),
        receipt_poll: Duration::from_millis(250),
    };
    let from = args
        .from_node
        .as_deref()
        .zip(args.prior_run.as_deref())
        .map(|(id, prior_run)| execute::FromNode { id, prior_run });
    if args.detach {
        let prepared = match execute::prepare_new_from(
            &req,
            args_present.then(|| req.args.clone()),
            from,
            &mut |e| renderer.emit(e),
        )
        .await
        {
            Ok(prepared) => prepared,
            Err(exit) => return exit_code(exit),
        };
        let run_id = prepared.dir.run_id().as_str().to_owned();
        let run_dir = prepared.dir.path().to_owned();
        let executable = match std::env::current_exe() {
            Ok(path) => path,
            Err(e) => return fail(e, 1),
        };
        match execute::spawn_detached(prepared, &executable, &extra) {
            Ok((_, trouble)) => {
                if let Some(trouble) = trouble {
                    eprintln!("{}", safe(&trouble));
                }
                if args.json {
                    renderer.json(&json!({"run_id":run_id,"run_dir":run_dir,"detached":true}));
                } else {
                    renderer.text(&format!(
                        "run {} detached in {}\n",
                        safe(&run_id),
                        safe(&run_dir.to_string_lossy())
                    ));
                }
                if renderer.failed { 1 } else { 0 }
            }
            Err(e) => fail(format!("could not detach workflow: {e}"), 1),
        }
    } else {
        let input = args_present.then(|| req.args.clone());
        let exit = execute::run_new_from(req, input, from, &mut |e| renderer.emit(e)).await;
        if renderer.failed { 1 } else { exit_code(exit) }
    }
}
/// Prints the help a command line asks for and returns the exit code. `None` when the line
/// asks for anything else.
pub fn help(args: &[String]) -> Option<std::process::ExitCode> {
    let error = parse(args).err()?;
    (error.kind() == clap::error::ErrorKind::DisplayHelp).then(|| {
        print!("{error}");
        std::process::ExitCode::SUCCESS
    })
}

pub fn entry(args: &[String], hermes: &talaria_app::config::HermesConfig) -> u8 {
    let args = match parse_with_profile(args, hermes.default_profile.as_deref()) {
        Ok(args) => args,
        Err(error) => {
            let code = if error.use_stderr() { 2 } else { 0 };
            if code == 0 {
                print!("{error}");
            } else {
                eprint!("{}", neutralise(&error.to_string()));
            }
            return code;
        }
    };
    if !args.local
        && !crate::setup_cmd::has_hermes_home_env()
        && let Some(remote_name) = hermes.default_remote.as_deref()
    {
        eprintln!(
            "talaria: [hermes] default_remote is set to \"{remote_name}\", and workflow commands require a local Hermes gateway.\nNext step: pass --local or set HERMES_HOME to use a local gateway, or change default_remote with talaria setup."
        );
        return 2;
    }
    crate::args::start_flight("workflow");
    match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(run(args)),
        Err(e) => fail(e, 1),
    }
}

/// Resolve names before runner preflight; an edited installed script always wins.
pub fn resolve_run_script(arg: &str, dir: &std::path::Path) -> Result<PathBuf, (String, u8)> {
    use talaria_workflow::builtins::{InstallMode, ScriptArg, install, resolve_script_arg};
    match resolve_script_arg(arg, dir).map_err(|e| (e, 2))? {
        ScriptArg::Path(path) | ScriptArg::Named { path, .. } => Ok(path),
        ScriptArg::MissingBuiltin { name, path } => {
            install(dir, InstallMode::MissingOnly).map_err(|e| {
                (
                    format!(
                        "could not install built-in workflows into {}: {e}",
                        dir.display()
                    ),
                    1,
                )
            })?;
            eprintln!("installed built-in workflows into {}", dir.display());
            match resolve_script_arg(arg, dir) {
                Ok(ScriptArg::Named { path, .. }) => Ok(path),
                _ => Err((
                    format!(
                        "built-in workflow '{name}' is still missing from {}: {} is not a regular file",
                        dir.display(),
                        path.display()
                    ),
                    1,
                )),
            }
        }
    }
}

#[cfg(test)]
mod leftover_text_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_build_stamp_comes_from_the_build_script() {
        let stamp = build_stamp();
        assert!(!stamp.talaria_commit.is_empty());
        assert!(
            ["clean", "modified", "unknown"].contains(&stamp.talaria_tree.as_str()),
            "{stamp:?}"
        );
        // A commit is known exactly when the tree state is.
        assert_eq!(
            stamp.talaria_commit == "unknown",
            stamp.talaria_tree == "unknown"
        );
    }

    #[test]
    fn leftovers_are_plain_lines_and_absent_when_empty() {
        assert_eq!(leftovers_text(&json!([]), &Value::Null), "");
        let text = leftovers_text(
            &json!(["agent a, session s, working folder /w: moved"]),
            &json!([
                {"path": "/w/one", "changed_files": 1},
                {"path": "/w/two", "changed_files": 3}
            ]),
        );
        assert_eq!(
            text,
            "Untracked work found on agent routes:\n  agent a, session s, working folder /w: moved\nUncommitted changes left in agent working folders:\n  /w/one: 1 changed file\n  /w/two: 3 changed files\n"
        );
    }

    #[test]
    fn the_closing_line_puts_problems_before_the_hint_and_adds_nothing_without_them() {
        let spend = SpendView {
            tokens: 10,
            cache_read_tokens: 0,
            cache_unknown_turns: 0,
            money_usd: None,
            money_source: "unknown".into(),
        };
        let quiet = closing_line("r1", "completed", &spend, None, &Default::default());
        assert!(!quiet.contains("Attention"), "{quiet}");
        let warning = runner::RunAttention {
            guardrail_halts: vec![runner::runs::GuardrailHalt {
                label: "researcher".into(),
                reason: "Hermes stopped a turn after it stopped making progress".into(),
            }],
            ..Default::default()
        };
        assert!(
            closing_line("r1", "completed", &spend, None, &warning)
                .contains("Attention: 1 agent stopped making progress")
        );
        assert!(!quiet.contains("Script status"), "{quiet}");
        assert!(
            quiet.ends_with(" Full result: talaria workflow result --json r1"),
            "{quiet}"
        );
        let attention = runner::RunAttention {
            failed_agents: 2,
            cut_short_agents: 1,
            uncommitted_edits: 1,
            saved_branches: 1,
            phases_not_started: 2,
            phases_not_started_names: vec!["Verify".into(), "Synthesize".into()],
            script_status: Some("partial".into()),
            guardrail_halts: vec![],
            recovered_reports: vec![],
        };
        let line = closing_line("r1", "completed", &spend, None, &attention);
        let hint = line.find(" Full result: ").unwrap();
        let tail = &line[..hint];
        assert!(
            tail.ends_with(
                " Script status \"partial\"; phases not started: Verify, Synthesize. Attention: 1 agent left uncommitted edits (1 saved to a branch); 1 agent cut short; 2 agents failed."
            ),
            "{line}"
        );
        assert_eq!(
            &line[hint..],
            " Full result: talaria workflow result --json r1",
            "{line}"
        );
        // The outcome word itself is unchanged.
        assert!(line.starts_with("run r1 completed: "), "{line}");
        let marks = attention_marks(&attention);
        assert_eq!(
            marks,
            "  failed 2  cut short 1  uncommitted edits 1  saved branches 1  script status \"partial\"  phases not started: Verify, Synthesize"
        );
        assert_eq!(attention_marks(&Default::default()), "");
    }

    #[test]
    fn a_clean_run_that_ended_early_by_its_own_choice_shows_no_attention() {
        // A review with no findings returns "reviewed" after its first phase.
        let spend = SpendView {
            tokens: 10,
            cache_read_tokens: 0,
            cache_unknown_turns: 0,
            money_usd: Some(0.01),
            money_source: "estimated".into(),
        };
        let attention = runner::RunAttention {
            phases_not_started: 2,
            phases_not_started_names: vec!["Verify".into(), "Synthesize".into()],
            script_status: Some("reviewed".into()),
            ..Default::default()
        };
        let line = closing_line("r1", "completed", &spend, None, &attention);
        assert!(!line.contains("Attention"), "{line}");
        assert!(
            line.contains(
                ". Script status \"reviewed\"; phases not started: Verify, Synthesize. Full result: "
            ),
            "{line}"
        );
        // Phases alone, many of them: the first few are named and the rest counted.
        let many = runner::RunAttention {
            phases_not_started: 5,
            phases_not_started_names: ["A", "B", "C", "D", "E"].map(String::from).to_vec(),
            ..Default::default()
        };
        assert!(
            closing_line("r1", "completed", &spend, None, &many)
                .contains(". Phases not started: A, B, C, and 2 more. Full result: "),
            "{many:?}"
        );
        // A count without names still says how many.
        let counted = runner::RunAttention {
            phases_not_started: 1,
            ..Default::default()
        };
        assert!(attention_marks(&counted).contains("1 phase not started"));
    }

    #[test]
    fn the_closing_line_stays_short_in_the_worst_case() {
        // Every text field at its longest (a long status, many long phase names, a long money
        // source, the longest money and token wording), with `big` tokens and `count` agents.
        let line = |big: u64, count: u32, money_usd: Option<f64>| {
            let spend = SpendView {
                tokens: big,
                cache_read_tokens: big,
                cache_unknown_turns: count,
                money_usd,
                money_source: "x".repeat(500),
            };
            let attention = runner::RunAttention {
                failed_agents: count,
                cut_short_agents: count,
                uncommitted_edits: count,
                saved_branches: count,
                phases_not_started: count.max(50),
                phases_not_started_names: (0..50)
                    .map(|n| format!("{n}{}", "p".repeat(200)))
                    .collect(),
                script_status: Some("s".repeat(500)),
                guardrail_halts: vec![],
                recovered_reports: vec![],
            };
            closing_line(
                &"0".repeat(26),
                "completed_with_failures",
                &spend,
                None,
                &attention,
            )
        };
        // Realistic extremes: a trillion tokens and up to 999,999 agents or turns.
        for money in [None, Some(999_999.0)] {
            let realistic = line(999_999_999_999, 999_999, money);
            assert!(
                realistic.chars().count() < 600,
                "{} {realistic}",
                realistic.chars().count()
            );
        }
        // Every count at its type's maximum still leaves the line far below what Hermes keeps.
        let extreme = line(u64::MAX, u32::MAX, None);
        assert!(
            extreme.chars().count() < 640,
            "{} {extreme}",
            extreme.chars().count()
        );
        assert!(!extreme.contains('\n'), "{extreme}");
        assert!(
            extreme.ends_with(
                " Full result: talaria workflow result --json 00000000000000000000000000"
            )
        );
    }

    #[test]
    fn leftovers_name_the_saved_branch_and_say_plainly_when_nothing_is_missing() {
        let text = leftovers_text(
            &Value::Null,
            &json!([
                {"path": "/w/one", "changed_files": 2, "saved_branch": "talaria/wf/r/c-0-saved"},
                {"path": "/w/two", "changed_files": 0},
                {"path": "/w/three", "changed_files": 1, "tried_out": true},
                {"path": "/project", "changed_files": 0, "in_place": true,
                 "agents": ["writer", "checker"]}
            ]),
        );
        assert!(
            text.contains(
                "  /w/one: 2 changed files; a copy is saved on branch talaria/wf/r/c-0-saved\n"
            ),
            "{text}"
        );
        assert!(
            text.contains("  /w/two: git could not count the changes\nWhat agents of the swarm only tried out in their folders (no part of the work):\n  /w/three: 1 changed file\n"),
            "{text}"
        );
        assert!(
            text.contains("Folders agents ran in without worktree isolation (anything they changed is already there; nothing was saved):\n  /project: writer, checker\n"),
            "{text}"
        );
        assert!(!text.contains("edited"), "{text}");
        assert!(!text.contains("/project: 0 changed"), "{text}");
    }
}

#[cfg(test)]
mod waiting_for_reply_tests {
    use super::*;

    #[test]
    fn a_use_reply_wait_is_printed_as_waiting_for_the_operator_with_how_to_end_it() {
        let line = waiting_for_reply_json("RUN", "review", "KEY", "session-1");
        assert_eq!(line["event"], "waiting_for_reply");
        assert_eq!(line["waiting_for"], "operator");
        assert_eq!(
            (
                &line["run_id"],
                &line["label"],
                &line["key"],
                &line["session_id"]
            ),
            (
                &json!("RUN"),
                &json!("review"),
                &json!("KEY"),
                &json!("session-1")
            )
        );
        assert!(line["how"].as_str().unwrap().contains("continue"), "{line}");
        let text = waiting_for_reply_text("RUN", "review", "KEY", "session-1");
        assert!(
            text.starts_with(
                "waiting for a reply: run RUN agent review key KEY waits for the next reply on Hermes session session-1\n"
            ),
            "{text}"
        );
        assert!(text.contains("Nothing else ends this wait"), "{text}");
    }
}

#[cfg(test)]
mod gate_command_tests {
    use super::*;

    const RUN: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAV";

    fn words(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|part| part.to_string()).collect()
    }
    /// A runs directory with one run that started, and that finished when `finished` is set.
    fn runs_with(finished: bool) -> (tempfile::TempDir, PathBuf) {
        let runs = tempfile::tempdir().unwrap();
        let run = runs.path().join(RUN);
        fs::create_dir(&run).unwrap();
        fs::write(run.join("run.lock"), "").unwrap();
        fs::write(
            run.join("manifest.json"),
            json!({"v":1,"run_id":RUN,"created_at_ms":1000,
                "workflow":{"name":"fixture","script_sha256":"b".repeat(64)},"args":null,
                "started_at_ms":1000,"seed":7,"profile":"fixture","on_unknown":"wait",
                "talaria_version":"0.7.0","hermes":{},"roster":{},"approval_policy":{}})
            .to_string(),
        )
        .unwrap();
        let mut journal = format!(
            "{}\n",
            json!({"v":1,"seq":1,"at_ms":1000,"t":"run_started","run_id":RUN,
                "script_sha256":"b".repeat(64)})
        );
        if finished {
            journal.push_str(&format!(
                "{}\n",
                json!({"v":1,"seq":2,"at_ms":2000,"t":"run_finished","outcome":"completed",
                    "summary":{"completed":0,"failed":0,"skipped":0,"parked":0,"unfinished":0}})
            ));
        }
        fs::write(run.join("journal.jsonl"), journal).unwrap();
        (runs, run)
    }
    fn runner_of(run: &Path) -> File {
        let holder = File::options()
            .read(true)
            .write(true)
            .open(run.join("run.lock"))
            .unwrap();
        holder.try_lock().unwrap();
        holder
    }
    fn gate(runs: &Path, verb: &str, target: &str, json: bool) -> u8 {
        let runs = runs.to_string_lossy().into_owned();
        let mut parts = vec!["workflow", verb, target, "--runs-dir", runs.as_str()];
        if json {
            parts.push("--json");
        }
        match parse(&words(&parts)).unwrap().command {
            WorkflowCommand::Pause(args) => gate_command(args, true),
            WorkflowCommand::Unpause(args) => gate_command(args, false),
            other => panic!("not a gate command: {other:?}"),
        }
    }

    #[test]
    fn pause_and_unpause_take_a_run_and_the_usual_flags() {
        let WorkflowCommand::Pause(args) = parse(&words(&[
            "workflow",
            "pause",
            RUN,
            "--json",
            "--runs-dir",
            "/runs",
        ]))
        .unwrap()
        .command
        else {
            panic!()
        };
        assert_eq!(args.target, RUN);
        assert!(args.json);
        assert_eq!(args.runs_dir.as_deref(), Some(Path::new("/runs")));
        let WorkflowCommand::Unpause(args) = parse(&words(&["workflow", "unpause", RUN]))
            .unwrap()
            .command
        else {
            panic!()
        };
        assert_eq!(args.target, RUN);
        assert!(!args.json && args.runs_dir.is_none());
        for verb in ["pause", "unpause"] {
            assert!(parse(&words(&["workflow", verb])).is_err(), "{verb}");
            assert!(parse(&words(&["workflow", verb, ""])).is_err(), "{verb}");
        }
    }

    #[test]
    fn the_commands_exit_zero_on_a_live_run_and_refuse_finished_and_unknown_runs() {
        let (runs, run) = runs_with(false);
        let request = run.join("control/pause.json");
        // Nobody runs it yet: nothing to pause, and nothing written.
        assert_eq!(gate(runs.path(), "pause", RUN, false), 1);
        assert!(!request.exists());
        let _runner = runner_of(&run);
        for json in [false, true] {
            assert_eq!(gate(runs.path(), "pause", RUN, json), 0);
            assert!(request.exists());
            assert_eq!(gate(runs.path(), "pause", RUN, json), 0, "asked twice");
            assert!(request.exists());
            assert_eq!(gate(runs.path(), "unpause", RUN, json), 0);
            assert!(!request.exists());
            assert_eq!(gate(runs.path(), "unpause", RUN, json), 0, "asked twice");
        }
        // The run's folder is as good a name for it as its id.
        assert_eq!(gate(runs.path(), "pause", &run.to_string_lossy(), false), 0);
        assert!(request.exists());

        let (runs, run) = runs_with(true);
        for verb in ["pause", "unpause"] {
            assert_eq!(gate(runs.path(), verb, RUN, false), 1, "{verb}");
            assert!(!run.join("control/pause.json").exists(), "{verb}");
            assert_eq!(
                gate(runs.path(), verb, "01ARZ3NDEKTSV4RRFFQ69G5F00", true),
                2,
                "{verb}"
            );
        }
        assert_eq!(
            fs::read_dir(runs.path()).unwrap().count(),
            1,
            "an unknown run made no folder"
        );
    }

    #[test]
    fn the_text_says_what_the_gate_is_and_how_to_open_it() {
        let change = |gate, changed, status| GateChange {
            run_id: RUN.into(),
            gate,
            changed,
            status,
            run_dir: PathBuf::from("/runs").join(RUN),
        };
        let running = runner::RunStatus::Running;
        assert_eq!(
            gate_text(&change(GateState::Paused, true, running), ""),
            format!(
                "paused run {RUN}: agent turns that already started will finish, and no new turn starts until talaria workflow unpause {RUN}\n"
            )
        );
        assert_eq!(
            gate_text(
                &change(GateState::Paused, false, running),
                " --runs-dir /runs"
            ),
            format!(
                "run {RUN} is already paused; talaria workflow unpause --runs-dir /runs {RUN} lets new agent turns start\n"
            )
        );
        assert_eq!(
            gate_text(&change(GateState::Open, true, running), ""),
            format!("unpaused run {RUN}: new agent turns can start again\n")
        );
        assert_eq!(
            gate_text(&change(GateState::Open, false, running), ""),
            format!("run {RUN} was not paused; new agent turns can start\n")
        );
        let starting = runner::RunStatus::Starting;
        assert!(
            gate_text(&change(GateState::Paused, true, starting), "")
                .ends_with(". The run is still starting; its runner holds its first turn too\n")
        );
        assert!(
            !gate_text(&change(GateState::Open, true, starting), "").contains("still starting")
        );
        // A run id is somebody's folder name: it cannot draw on the terminal.
        let odd = GateChange {
            run_id: "a\u{1b}[2Jb\nc".into(),
            ..change(GateState::Open, true, running)
        };
        let text = gate_text(&odd, "");
        assert!(!text.contains('\u{1b}'), "{text:?}");
        assert_eq!(text.matches('\n').count(), 1, "{text:?}");
    }

    #[test]
    fn the_json_names_the_run_its_status_its_gate_and_whether_anything_changed() {
        let line = gate_json(&GateChange {
            run_id: RUN.into(),
            gate: GateState::Paused,
            changed: true,
            status: runner::RunStatus::Parked,
            run_dir: PathBuf::from("/runs").join(RUN),
        });
        assert_eq!(
            line,
            json!({"run_id": RUN, "status": "parked", "gate": "paused", "changed": true})
        );
        let line = gate_json(&GateChange {
            run_id: RUN.into(),
            gate: GateState::Open,
            changed: false,
            status: runner::RunStatus::Starting,
            run_dir: PathBuf::from("/runs").join(RUN),
        });
        assert_eq!(
            line,
            json!({"run_id": RUN, "status": "starting", "gate": "open", "changed": false})
        );
    }

    #[test]
    fn the_list_marks_a_paused_run_and_its_json_carries_the_gate() {
        let (runs, run) = runs_with(false);
        let row = |json: bool| render_list(&runner::discover_runs(runs.path()), json);
        let gate_of =
            |text: String| serde_json::from_str::<Value>(&text).unwrap()[0]["gate"].clone();
        // No runner: no gate, and the line is the one a reader already knows.
        assert!(
            row(false).contains("  fixture  interrupted  agents 0/0  "),
            "{}",
            row(false)
        );
        assert_eq!(gate_of(row(true)), Value::Null);
        let _runner = runner_of(&run);
        assert!(
            row(false).contains("  fixture  running  agents 0/0  "),
            "{}",
            row(false)
        );
        assert_eq!(gate_of(row(true)), json!("open"));
        assert_eq!(gate(runs.path(), "pause", RUN, false), 0);
        assert!(
            row(false).contains("  fixture  running  gate paused  agents 0/0  "),
            "{}",
            row(false)
        );
        assert_eq!(gate_of(row(true)), json!("paused"));
        assert_eq!(gate(runs.path(), "unpause", RUN, false), 0);
        assert!(!row(false).contains("gate"), "{}", row(false));
        assert_eq!(gate_of(row(true)), json!("open"));
        // A request that cannot be read: the list says that it does not know.
        fs::create_dir_all(run.join("control/pause.json")).unwrap();
        assert!(
            row(false).contains("  fixture  running  gate unknown  agents 0/0  "),
            "{}",
            row(false)
        );
        assert_eq!(gate_of(row(true)), json!("unknown"));
    }

    #[test]
    fn the_unpause_hint_names_the_runs_directory_the_run_is_really_in() {
        // The run was named by its folder, which is not in the configured runs directory.
        let (runs, run) = runs_with(false);
        let _runner = runner_of(&run);
        let elsewhere = tempfile::tempdir().unwrap();
        let change = request_pause(elsewhere.path(), &run.to_string_lossy(), 5).unwrap();
        let resolved = fs::canonicalize(runs.path()).unwrap();
        let flag = runs_flag_of(&change);
        assert_eq!(flag, format!(" --runs-dir {}", resolved.display()));
        let said = gate_text(&change, &flag);
        assert!(
            said.contains(&format!(
                "talaria workflow unpause --runs-dir {} {RUN}",
                resolved.display()
            )),
            "{said}"
        );
        // The command the hint gives finds the run and opens its gate.
        assert_eq!(gate(&resolved, "unpause", RUN, false), 0);
        assert!(!run.join("control/pause.json").exists());
        // With the wrong runs directory, as the hint used to have it, the run is not found.
        assert_eq!(gate(elsewhere.path(), "unpause", RUN, false), 2);
    }

    #[test]
    fn a_control_folder_that_is_a_link_fails_the_command_and_touches_nothing() {
        #[cfg(unix)]
        {
            let (runs, run) = runs_with(false);
            let _runner = runner_of(&run);
            let elsewhere = tempfile::tempdir().unwrap();
            let file = elsewhere.path().join("pause.json");
            fs::write(&file, "somebody else's file").unwrap();
            std::os::unix::fs::symlink(elsewhere.path(), run.join("control")).unwrap();
            for verb in ["pause", "unpause"] {
                assert_eq!(gate(runs.path(), verb, RUN, false), 1, "{verb}");
                assert_eq!(fs::read_to_string(&file).unwrap(), "somebody else's file");
                assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 1, "{verb}");
            }
        }
    }
}
