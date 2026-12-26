//! A whole swarm that changes files, with scripted agents: no gateway, no key and no tokens.
//!
//! Three workers: `@parser` and `@polish` share a file, and `@tests` also changes one that it may
//! not change. The run is killed in the middle and goes on. Then you see the board and the branch
//! with the joined work.
use futures_util::future::BoxFuture;
use serde_json::{Value, json};
use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use talaria_workflow::{
    engine::*,
    hermes::{ExplicitLaunch, LaunchDefaults, WorktreeProvider},
    journal::{fake_gateway::*, *},
    swarm::{
        board::{FILE, Post, read_from},
        land::Landed,
    },
    worktree::GitWorktrees,
};

type Done<T> = Result<T, Box<dyn Error>>;

const SCRIPT: &str = r#"export const meta = {name: 'footer', description: 'Draw the footer once.'};
return await swarm({
  charter: {
    goal: 'Draw the footer once.',
    criteria: ['It is drawn once.', 'A test shows it.'],
    files: {allowed: ['src/', 'tests/'], off_limits: ['tests/golden/']},
  },
  roles: {
    coordinator: {tools: ['file'], ladder: [['strong']]},
    worker: {tools: ['file', 'terminal'], ladder: [['cheap']]},
  },
});"#;

/// What an agent writes into a file and commits, by the start of its label.
const WORK: [(&str, &str, &str); 4] = [
    ("@parser", "src/footer.txt", "drawn once\n"),
    (
        "@polish",
        "src/footer.txt",
        "drawn once, in the right colour\n",
    ),
    ("@tests", "tests/footer.txt", "it is drawn once\n"),
    ("@tests", "tests/golden/footer.txt", "made to fit\n"),
];

fn git(folder: &Path, args: &[&str]) -> Done<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(args)
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into());
    }
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

/// An agent works here when its answer has come. After a kill it finds what it did before.
fn work(label: &str, folder: &Path) -> Done<()> {
    let own = WORK.iter().filter(|(who, ..)| label.starts_with(who));
    for (who, file, text) in own {
        let subject = format!("{who}: {file}");
        if git(folder, &["log", "--format=%s"])?
            .lines()
            .any(|line| line == subject)
        {
            continue;
        }
        fs::create_dir_all(folder.join(file).parent().ok_or("no folder")?)?;
        fs::write(folder.join(file), text)?;
        git(folder, &["add", file])?;
        git(folder, &["commit", "-q", "-m", &subject])?;
    }
    Ok(())
}

#[derive(Clone)]
struct Launch(ExplicitLaunch);
impl LaunchResolver for Launch {
    fn resolve(&self, request: &AgentRequest) -> Result<ResolvedLaunch, String> {
        let model = request.tier.clone().unwrap_or_default();
        self.0.complete(request, model, "scripted".into(), None)
    }
    fn worktrees(&self) -> Option<Arc<dyn WorktreeProvider>> {
        self.0.worktrees()
    }
}
struct Policy(Launch);
impl TurnPolicy for Policy {
    fn first_turn(&self, request: &AgentRequest, _: &ResolvedLaunch) -> String {
        request.prompt.clone()
    }
    fn after_turn(&self, request: &AgentRequest, turns: &[SettledTurn]) -> NextStep {
        let said = turns.last().and_then(|turn| turn.final_text.as_deref());
        let value = serde_json::from_str(said.unwrap_or_default()).unwrap_or(Value::Null);
        let folder = self.0.resolve(request).ok().and_then(|launch| launch.cwd);
        let worked = work(&request.label, Path::new(&folder.unwrap_or_default()));
        NextStep::Finish(match worked {
            Ok(()) => AgentOutcome::Completed(value),
            Err(error) => AgentOutcome::Failed {
                reason: error.to_string(),
            },
        })
    }
}
struct Gate;
impl AdmissionGate for Gate {
    fn acquire(
        &self,
        _: &AgentRequest,
        _: &ResolvedLaunch,
        _: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        Box::pin(async { GateDecision::Proceed(GatePermit::noop()) })
    }
    fn budget(&self) -> BudgetSnapshot {
        BudgetSnapshot {
            tokens_total: Some(1_000_000),
            ..BudgetSnapshot::default()
        }
    }
}

fn answers() -> Vec<ScriptRule> {
    let piece = |id: &str, worker: &str, title: &str, files: &[&str]| {
        json!({"piece": id, "worker": worker, "title": title, "why": "The goal needs it.", "from": "goal",
            "needs": [], "brief": title, "done_when": "It is committed.", "files": files})
    };
    let pieces = [
        piece("draw", "@parser", "Draw it once", &["src/footer.txt"]),
        piece(
            "colour",
            "@polish",
            "Put the colour right",
            &["src/footer.txt"],
        ),
        piece("test", "@tests", "Test it", &["tests/footer.txt"]),
    ];
    let coordinator = |pieces: &[Value], done: bool| {
        json!({"plan": "One draws, one polishes, one tests.", "questions": [], "pieces": pieces, "met": [],
            "done": done, "answer": if done { "The footer is drawn once." } else { "" }})
    };
    let rule = |text: &str, says: Value| ScriptRule {
        text_contains: Some(text.into()),
        final_text: says.to_string(),
        duration: Duration::from_millis(400),
        ..ScriptRule::default()
    };
    vec![
        rule("Coordinator turn 1.", coordinator(&pieces, false)),
        // It counts once every result is there.
        rule("You coordinate a swarm", coordinator(&[], true)),
        rule(
            "a worker in a swarm",
            json!({"summary": "Done and committed.", "not_done": []}),
        ),
    ]
}

/// One execution of the run, in a process of its own so that it can be killed.
async fn execute(run: &Path) -> Done<()> {
    let root = run.parent().ok_or("no root")?;
    let state = root.join("gateway.json");
    let gateway = match state.exists() {
        true => FakeGateway::load_state(&state)?,
        false => FakeGateway::new().with_script(answers()),
    };
    let dir = RunDir::open(run)?;
    let id = dir.run_id().as_str().to_owned();
    let source = root.join("project");
    let launch = Launch(ExplicitLaunch::new(LaunchDefaults {
        profile: "fixture".into(),
        cwd: source.clone(),
        toolsets: None,
        worktrees: Some(Arc::new(GitWorktrees::new(run.into(), source, id))),
    }));
    let journal = Arc::new(RunJournal::open(dir, SCRIPT).await?.0);
    let config = journal.engine_config(&launch)?;
    let backend = JournaledBackend::new(
        journal.clone(),
        gateway.autosave(state),
        Policy(launch.clone()),
        launch,
        Gate,
        RetryPolicy::default(),
    );
    let (events, received) = tokio::sync::mpsc::unbounded_channel();
    let forward = journal.forward_events(received);
    let outcome = talaria_workflow::engine::run(
        parse_script(SCRIPT)?,
        config,
        Arc::new(backend),
        Arc::new(MapResolver::new()),
        events,
        tokio_util::sync::CancellationToken::new(),
    )
    .await;
    forward.await??;
    let RunOutcome::Completed { .. } = outcome else {
        return Err(format!("{outcome:?}").into());
    };
    journal.finish(RunOutcomeKind::Completed).await?;
    Ok(())
}

fn begin(root: &Path) -> Done<PathBuf> {
    let project = root.join("project");
    fs::create_dir_all(project.join("src"))?;
    fs::write(project.join("src/footer.txt"), "drawn twice\n")?;
    git(&project, &["init", "-q", "-b", "main"])?;
    git(&project, &["config", "user.name", "Example"])?;
    git(
        &project,
        &["config", "user.email", "example@example.invalid"],
    )?;
    git(&project, &["add", "."])?;
    git(
        &project,
        &["commit", "-q", "-m", "a footer that is drawn twice"],
    )?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
    let manifest = NewManifest {
        workflow_name: "footer".into(),
        args: None,
        started_at_ms: now.as_millis() as i64,
        seed: 42,
        profile: "fixture".into(),
        on_unknown: OnUnknown::Fail,
        talaria_version: env!("CARGO_PKG_VERSION").into(),
        build: Default::default(),
        hermes: json!({}),
        roster: json!({}),
        approval_policy: json!({}),
    };
    let dir = RunDir::create(root, manifest, SCRIPT)?;
    let launch = json!({"cwd": project});
    fs::write(dir.path().join("launch.json"), launch.to_string())?;
    Ok(dir.path().into())
}

fn show(run: &Path) -> Done<()> {
    let mut last: Option<Landed> = None;
    println!("\nThe board:");
    for line in read_from(&run.join(FILE), 0)?.0 {
        let says = match line.post {
            Post::Piece {
                piece,
                worker,
                files,
                ..
            } => {
                format!(
                    "hands {piece} to {worker}, who may change {}",
                    files.join(", ")
                )
            }
            Post::Started { piece, .. } => format!("starts {piece}"),
            Post::Result { piece, outside, .. } if !outside.is_empty() => {
                format!(
                    "is done with {piece}, but also changed {}",
                    outside.join(", ")
                )
            }
            Post::Result { piece, .. } => format!("is done with {piece}"),
            Post::Landed(landed) => {
                let pieces: Vec<&str> = landed.pieces.iter().map(|one| &*one.piece).collect();
                let says = format!("joins the work of {}", pieces.join(" and "));
                last = Some(*landed);
                says
            }
            Post::Closed { answer, .. } => format!("ends the swarm: {answer}"),
            _ => continue,
        };
        println!("  {:>12}  {says}", line.by);
    }
    let last = last.ok_or("nothing was joined")?;
    let branch = last.branch.unwrap_or_default();
    println!("\nThe joined work is on {branch}:");
    let project = run.parent().ok_or("no root")?.join("project");
    let log = git(
        &project,
        &[
            "log",
            "--stat",
            "--format=%n  %s",
            &format!("main..{branch}"),
        ],
    )?;
    println!("{log}");
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Done<()> {
    if let Some(run) = std::env::args_os().nth(1) {
        return execute(Path::new(&run)).await;
    }
    let root = tempfile::Builder::new()
        .prefix("talaria-swarm-files-")
        .tempdir()?
        .keep();
    let root = root.canonicalize()?;
    let run = begin(&root)?;
    let itself = std::env::current_exe()?;
    println!("Three workers change files in {}.", root.display());
    let mut runner = Command::new(&itself).arg(&run).spawn()?;
    // Kill it while the workers work.
    loop {
        let board = fs::read_to_string(run.join(FILE)).unwrap_or_default();
        if board.contains(r#""type":"started""#) {
            break;
        }
        if let Some(status) = runner.try_wait()? {
            return Err(format!("the run ended too early: {status}").into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(200));
    runner.kill()?;
    runner.wait()?;
    println!("Killed the runner while they worked. It goes on.");
    let status = Command::new(&itself).arg(&run).status()?;
    if !status.success() {
        return Err(format!("the resumed run failed: {status}").into());
    }
    show(&run)
}
