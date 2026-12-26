#![cfg(feature = "fake-gateway")]
//! What becomes of the copies of the project that a swarm's members work in, with real Git.
use super::swarm_journal::*;
use crate::support::harness::*;
use futures_util::future::BoxFuture;
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    time::Duration,
};
use talaria_workflow::{
    engine::{AgentRequest, BudgetSnapshot, CallId, EngineEvent},
    hermes::WorktreeProvider,
    journal::{
        AdmissionGate, GateDecision, GateReason, PortError, Record, RecordLine, ResolvedLaunch,
        fake_gateway::{FakeGateway, ScriptRule},
    },
    worktree::GitWorktrees,
};

fn git(folder: &Path, args: &[&str]) -> String {
    let identity = ["-c", "user.name=T", "-c", "user.email=t@example.invalid"];
    let mut git = Command::new("git");
    let out = git.arg("-C").arg(folder).args(identity).args(args);
    let out = out.output().unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// What the agents do in their folders. It is done when a folder is handed out.
type Work = fn(&AgentRequest, &Path);
struct Folders {
    git: GitWorktrees,
    work: Work,
    /// Each folder that was handed out, with its label and the folders there were before it.
    given: Mutex<Vec<(String, PathBuf, usize)>>,
    /// Whether to panic instead of removing something.
    broken: bool,
}
impl WorktreeProvider for Folders {
    fn worktree_for(&self, request: &AgentRequest) -> Result<PathBuf, String> {
        let others = self.git.list().len();
        let folder = self.git.worktree_for(request)?;
        (self.work)(request, &folder);
        let mut given = self.given.lock().unwrap();
        given.push((request.label.clone(), folder.clone(), others));
        Ok(folder)
    }
    fn remove_untouched(&self, call: &CallId) -> Result<(), String> {
        assert!(!self.broken, "the removal broke");
        self.git.remove_untouched(call)
    }
}

struct Run {
    harness: Harness,
    folders: Arc<Folders>,
    script: String,
    repo: PathBuf,
}
fn one_worker() -> Vec<ScriptRule> {
    vec![
        rule(
            "coordinator #1",
            &plan(&[piece("layout", "@layout", &[])]),
            1,
            None,
        ),
        rule("@layout layout", &found("It draws once."), 1, None),
        rule("coordinator #2", &done("The resize draws it."), 1, None),
        rule("alone", "I looked.", 1, None),
    ]
}
fn new_run(work: Work, broken: bool) -> Run {
    let script = source(&format!(
        "const answer = {SWARM};\nawait agent('Look.', {{label: 'alone', isolation: 'worktree'}});\nreturn answer.answer;"
    ));
    let mut harness = swarm_run(&script, one_worker());
    let repo = harness.temp.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    std::fs::write(repo.join("code.txt"), "1").unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "first"]);
    let id = harness.dir.run_id().as_str().to_owned();
    let folders = Arc::new(Folders {
        git: GitWorktrees::new(harness.path().to_owned(), repo.clone(), id),
        work,
        given: Mutex::default(),
        broken,
    });
    harness.resolver.worktrees = Some(folders.clone());
    Run {
        harness,
        folders,
        script,
        repo,
    }
}
impl Run {
    async fn end(&self) -> RunData {
        let run = self.harness.run_with(&self.script, Purse).await;
        assert_eq!(result(run.outcome.clone()), "The resize draws it.");
        run
    }
    /// The labels of the agents whose folder and branch are still there.
    fn left(&self) -> Vec<String> {
        let given = self.folders.given.lock().unwrap();
        let mut left = Vec::new();
        for (label, folder, _) in &*given {
            let name = folder.file_name().unwrap().to_str().unwrap();
            let pattern = format!("refs/heads/talaria/wf/*/{name}");
            let branch = git(&self.repo, &["for-each-ref", &pattern]);
            assert_eq!(folder.exists(), !branch.is_empty(), "{label}: {branch}");
            assert_eq!(folder.exists(), folder.with_extension("json").exists());
            if folder.exists() && !left.contains(label) {
                left.push(label.clone());
            }
        }
        left
    }
}

#[tokio::test(start_paused = true)]
async fn the_folders_that_nobody_changed_are_gone_when_the_next_turn_starts() {
    let run = new_run(|_, _| {}, false);
    let data = run.end().await;
    // An agent that is no member of a swarm keeps its folder.
    assert_eq!(run.left(), ["alone"]);
    let given = run.folders.given.lock().unwrap();
    let others: Vec<_> = given
        .iter()
        .map(|(label, _, n)| (label.as_str(), *n))
        .collect();
    assert_eq!(
        others,
        [
            ("coordinator #1", 0),
            ("@layout layout", 0),
            ("coordinator #2", 0),
            ("alone", 0)
        ]
    );
    // Nothing is said about it.
    let said = |event: &EngineEvent| matches!(event, EngineEvent::Log { .. });
    assert!(!data.events.iter().any(said), "{:?}", data.events);
    let noted = |line: RecordLine| match line.record {
        Record::Engine {
            event: Some(EngineEvent::Log { message, .. }),
            ..
        } => Some(message),
        _ => None,
    };
    let notes: Vec<String> = run
        .harness
        .records()
        .into_iter()
        .filter_map(noted)
        .collect();
    assert!(notes.is_empty(), "{notes:?}");
}

#[tokio::test(start_paused = true)]
async fn a_folder_with_work_in_it_stays() {
    let commit: Work = |request, folder| {
        if request.label == "@layout layout" {
            git(folder, &["commit", "-q", "--allow-empty", "-m", "work"]);
        }
    };
    let change: Work = |request, folder| {
        if request.label == "@layout layout" {
            std::fs::write(folder.join("code.txt"), "2").unwrap();
        }
    };
    for work in [commit, change] {
        let run = new_run(work, false);
        run.end().await;
        assert_eq!(run.left(), ["@layout layout", "alone"]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_removal_that_goes_wrong_changes_nothing_for_the_run() {
    let locked: Work = |_, folder| drop(git(folder, &["worktree", "lock", "."]));
    for (work, broken) in [(locked, false), ((|_, _| {}) as Work, true)] {
        let run = new_run(work, broken);
        run.end().await;
        let all = [
            "coordinator #1",
            "@layout layout",
            "coordinator #2",
            "alone",
        ];
        assert_eq!(run.left(), all);
    }
}

/// Someone types into the session of a member.
async fn goes_on_with_the_worker(gateway: &FakeGateway) {
    let session = loop {
        let sessions = gateway.stats().admissions_by_session;
        if sessions.len() == 2 {
            let mut newest = sessions.into_iter();
            break newest.find(|(_, ids)| ids[0] == "admission-2").unwrap().0;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    let person = rule("person", "Yes.", 100_000, None);
    gateway.continue_session(&session, person).unwrap();
}

/// Someone types into the session of a member while its turn runs. Hermes starts that message
/// when the turn has ended, in the same folder.
#[tokio::test(start_paused = true)]
async fn a_folder_that_somebody_goes_on_in_stays() {
    let run = new_run(|_, _| {}, false);
    let mut rules = one_worker();
    rules[1].hold = Some("worker".into());
    run.harness.gateway.set_rules(rules);
    let person = async {
        goes_on_with_the_worker(&run.harness.gateway).await;
        run.harness.gateway.release("worker");
    };
    beside(person, run.end()).await;
    assert_eq!(run.left(), ["@layout layout", "alone"]);
}

/// Hermes takes eight seconds to end the session of a member, and someone types into it in the
/// meantime.
#[tokio::test(start_paused = true)]
async fn a_folder_that_somebody_goes_on_in_while_its_session_ends_stays() {
    let run = new_run(|_, _| {}, false);
    let harness = &run.harness;
    harness.gateway.answer_ends(Duration::from_secs(8), None);
    let person = async {
        let over = |line: &RecordLine| matches!(line.record, Record::CallFinished { .. });
        while harness.records().iter().filter(|line| over(line)).count() < 2 {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(harness.gateway.closed_sessions().len(), 1);
        goes_on_with_the_worker(&harness.gateway).await;
    };
    beside(person, run.end()).await;
    assert_eq!(run.left(), ["@layout layout", "alone"]);
}

/// Without its answer nobody knows whether Hermes still has the session open for others.
#[tokio::test(start_paused = true)]
async fn a_folder_stays_when_hermes_did_not_confirm_the_end_of_its_session() {
    let refused = PortError::Refused {
        reason: "not_detached".into(),
        field: None,
        detail: None,
    };
    let hour = Duration::from_secs(3600);
    for (after, error) in [(Duration::ZERO, Some(refused)), (hour, None)] {
        let run = new_run(|_, _| {}, false);
        run.harness.gateway.answer_ends(after, error);
        run.end().await;
        let all = [
            "coordinator #1",
            "@layout layout",
            "coordinator #2",
            "alone",
        ];
        assert_eq!(run.left(), all, "{after:?}");
    }
}

/// The budget is used up once the agents got so many prompts.
#[derive(Clone)]
struct Spent(FakeGateway, u32);
impl AdmissionGate for Spent {
    fn acquire(
        &self,
        request: &AgentRequest,
        launch: &ResolvedLaunch,
        reason: GateReason,
    ) -> BoxFuture<'static, GateDecision> {
        Purse.acquire(request, launch, reason)
    }
    fn budget(&self) -> BudgetSnapshot {
        Purse.budget()
    }
    fn budget_stop(&self) -> Option<String> {
        let used_up = self.0.stats().admissions >= self.1;
        used_up.then(|| "the budget is used up".into())
    }
}

/// The worker is stopped before it gets its prompt, or after an answer that it has to correct.
#[tokio::test(start_paused = true)]
async fn a_turn_that_runs_again_keeps_its_folder() {
    for prompts in [1, 2] {
        let run = new_run(|_, _| {}, false);
        let gateway = &run.harness.gateway;
        let mut rules = one_worker();
        rules[1].final_text = "no JSON".into();
        gateway.set_rules(rules);
        let budget = Spent(gateway.clone(), prompts);
        run.harness.run_with(&run.script, budget).await;
        assert_eq!(gateway.stats().admissions, prompts);
        assert_eq!(run.left(), ["@layout layout"], "{prompts}");
        // With more budget it goes on where it was.
        gateway.set_rules(one_worker());
        run.end().await;
        assert_eq!(run.left(), ["alone"], "{prompts}");
    }
}

/// The runner is killed at any point between the start of a turn and the removal of its folder.
/// Somebody may have gone on in the session since. The next runner did not follow that session
/// from its start, so it cannot tell.
#[tokio::test(start_paused = true)]
async fn a_folder_that_a_killed_run_did_not_remove_stays() {
    let whole = new_run(|_, _| {}, false);
    whole.end().await;
    let records = whole.harness.records();
    let ends = records.iter().filter_map(|line| match line.record {
        Record::CallFinished { .. } => Some(line.seq as usize),
        _ => None,
    });
    let turns = ["coordinator #1", "@layout layout", "coordinator #2"];
    for (turn, end) in turns.into_iter().zip(ends) {
        let before = (&records[end - 3].record, &records[end - 2].record);
        assert!(matches!(
            before,
            (Record::TurnAdmitted { .. }, Record::TurnSettled { .. })
        ));
        for end in [end - 2, end - 1, end] {
            let run = new_run(|_, _| {}, false);
            let harness = &run.harness;
            // The first line is written before an execution counts its lines.
            assert!(drive(harness, &run.script, end - 1).await.is_none());
            assert_eq!(run.left(), [turn]);
            harness.gateway.new_client();
            run.end().await;
            assert_eq!(run.left(), [turn, "alone"], "after record {end}");
            assert_eq!(harness.gateway.stats().admissions, 4, "{turn}");
        }
    }
}
