//! A detached run with ordinary agents around a swarm, killed in the middle and resumed, ends
//! as one that nobody touched: the same board, the same deliveries, no turn paid for twice.
#![cfg(unix)]

use crate::mock_gateway::{Behavior, HeadlessScenario, StandaloneGateway};

use rustix::process::{Pid, Signal, kill_process};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

/// How every turn ends, in the order in which the turns are let go. Each one ends only after
/// the end of the one before it is in the journal, so both runs see one order.
const TURNS: [(&str, &str); 9] = [
    ("Read the source.", "source"),
    ("Coordinator turn 1", "coordinator #1"),
    ("You are @layout", "@layout layout"),
    ("Coordinator turn 2", "coordinator #2"),
    ("You are @frames", "@frames frames"),
    ("Coordinator turn 3", "coordinator #3"),
    ("Read the history.", "history"),
    ("You are @resize", "@resize resize"),
    ("Coordinator turn 4", "coordinator #4"),
];

pub(crate) fn plan(pieces: &[Value], done: bool, answer: &str) -> String {
    json!({"plan": "Look at who draws it.", "questions": [], "pieces": pieces, "done": done, "answer": answer})
        .to_string()
}
fn piece(id: &str) -> Value {
    json!({"piece": id, "worker": format!("@{id}"), "title": format!("Read the {id} code"),
        "why": "It may draw the footer.", "from": "goal", "needs": [],
        "brief": format!("Read the {id} code."), "done_when": "You can say what it draws."})
}
/// The answer of the turn with this label, or why it fails.
fn answer(label: &str) -> Result<String, String> {
    let found = |text: &str| json!({"summary": text, "not_done": []}).to_string();
    Ok(match label {
        "source" => "The footer is in the bottom row.".into(),
        "coordinator #1" => plan(&[piece("layout"), piece("frames")], false, ""),
        "@layout layout" => found("The layout draws it once."),
        "coordinator #2" => plan(&[], false, ""),
        "@frames frames" => return Err("the model stopped answering".into()),
        "coordinator #3" => plan(&[piece("resize")], false, ""),
        "history" => "It began with the resize change.".into(),
        "@resize resize" => found("A resize draws it again before the first frame."),
        "coordinator #4" => plan(&[], true, "A resize draws it again."),
        "report" => "Fix the resize.".into(),
        other => panic!("no answer for {other}"),
    })
}

pub(crate) struct Place {
    temp: tempfile::TempDir,
    pub(crate) gateway: StandaloneGateway,
}
struct Ended {
    board: Vec<u8>,
    result: Value,
    delivered: Vec<String>,
}
/// Stops the detached runner of a test that failed.
pub(crate) struct Runner(pub(crate) PathBuf);
impl Drop for Runner {
    fn drop(&mut self) {
        // A test can end as soon as the folder is there, and the runner says who it is after that.
        let until = Instant::now() + Duration::from_secs(5);
        while pid(&self.0).is_none() && Instant::now() < until {
            thread::sleep(Duration::from_millis(20));
        }
        if let Some(pid) = pid(&self.0) {
            let _ = kill_process(pid, Signal::KILL);
            crate::support::discard_killed_profile(pid.as_raw_nonzero().get().cast_unsigned());
        }
    }
}
fn pid(folder: &Path) -> Option<Pid> {
    let runner: Value = serde_json::from_slice(&fs::read(folder.join("runner.json")).ok()?).ok()?;
    Pid::from_raw(i32::try_from(runner["pid"].as_i64()?).ok()?)
}
fn records(folder: &Path) -> Vec<Value> {
    fs::read_to_string(folder.join("journal.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}
/// Whether the last execution has ended. Its result is stored before it says so.
fn is_over(folder: &Path) -> bool {
    let bounds = ["run_started", "run_resumed", "run_finished"];
    let mut last = records(folder)
        .into_iter()
        .rev()
        .map(|record| record["t"].clone());
    let last = last.find(|kind| bounds.iter().any(|bound| kind == bound));
    last.is_some_and(|kind| kind == "run_finished")
}
fn wait_for(what: &str, mut condition: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(60);
    while !condition() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(20));
    }
}
/// The labels of the finished calls, in the order they were delivered to one execution.
fn delivered(records: &[Value], execution: usize) -> Vec<String> {
    let mut labels = BTreeMap::new();
    let mut out = Vec::new();
    let mut at = 0;
    for record in records {
        at += usize::from(record["t"] == "run_resumed");
        let event = &record["event"];
        if event["event"] == "agent_started" {
            let label = event["request"]["label"].as_str().unwrap().to_owned();
            labels.insert(event["request"]["call_id"].to_string(), label);
        }
        if event["event"] == "agent_finished" && at == execution {
            let kind = event["outcome"]["kind"].as_str().unwrap();
            out.push(format!("{}: {kind}", labels[&event["call_id"].to_string()]));
        }
    }
    out
}
fn finished(records: &[Value], label: &str) -> bool {
    let start = format!("{label}: ");
    (0..2).any(|execution| {
        delivered(records, execution)
            .iter()
            .any(|turn| turn.starts_with(&start))
    })
}

impl Place {
    pub(crate) fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("gateway");
        fs::create_dir(&home).unwrap();
        let gateway = StandaloneGateway::start(&home);
        gateway.configure_headless(HeadlessScenario::Complete);
        gateway.replay_after("prompt.submit", Vec::new());
        gateway.set_session_create_descriptor(
            &["tool", "tui", "cli"],
            &[
                "request_id",
                "source",
                "model",
                "provider",
                "reasoning",
                "cwd",
                "cwd_explicit",
                "toolsets",
                "skills",
                "max_turns",
            ],
        );
        let roster: Value =
            serde_json::from_str(include_str!("../data/runner/roster.json")).unwrap();
        gateway.set_model_options(roster.clone(), roster);
        gateway.hold_turns();
        let place = Self { temp, gateway };
        let config = place.path("config");
        fs::create_dir(&config).unwrap();
        let tier =
            |name| format!("[tiers.{name}]\nmodel = 'scripted-model'\nprovider = 'scripted'\n");
        fs::write(
            config.join("staffing.toml"),
            tier("strong") + &tier("cheap"),
        )
        .unwrap();
        // The agents of a swarm work in worktrees, so the run needs a repository.
        fs::create_dir(place.path("repo")).unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["commit", "-q", "--allow-empty", "-m", "first"],
        ] {
            let status = Command::new("git")
                .arg("-C")
                .arg(place.path("repo"))
                .args([
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                ])
                .args(args)
                .status()
                .unwrap();
            assert!(status.success());
        }
        place
    }
    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.temp.path().join(name)
    }
    /// A workflow command in this place, for one that takes no runs folder.
    pub(crate) fn bare(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_talaria"));
        command
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("bin").display()),
            )
            .env("HOME", self.temp.path())
            .env("HERMES_HOME", self.path("gateway"))
            .env("TALARIA_CONFIG_DIR", self.path("config"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .arg("workflow")
            .args(args);
        if let Some(profile) = crate::support::coverage_profile() {
            command.env("LLVM_PROFILE_FILE", profile);
        }
        command
    }
    pub(crate) fn workflow(&self, args: &[&str]) -> Command {
        let mut command = self.bare(args);
        command.arg("--runs-dir").arg(self.path("runs"));
        command
    }
    pub(crate) fn wait_for(&self, what: &str, condition: impl FnMut() -> bool) {
        wait_for(what, condition);
    }
    pub(crate) fn wait_for_outcome(&self, folder: &Path) {
        wait_for("the outcome", || is_over(folder));
    }
    fn start(&self) -> PathBuf {
        self.start_script(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/runner/scripts/swarm.js"),
        )
    }
    fn start_script(&self, script: &Path) -> PathBuf {
        let started = self
            .workflow(&[
                "run",
                "--detach",
                "--json",
                "--profile",
                "fixture",
                "--budget-tokens",
                "100000",
            ])
            .arg("--cwd")
            .arg(self.path("repo"))
            .arg(script)
            .output()
            .unwrap();
        assert!(started.status.success(), "{}", transcript(&started));
        let started: Value = serde_json::from_slice(&started.stdout).unwrap();
        assert_eq!(started["detached"], true);
        PathBuf::from(started["run_dir"].as_str().unwrap())
    }
    /// Start this script, let these turns end, and kill the runner.
    fn killed(&self, script: &str, turns: &[(&str, &str)]) -> PathBuf {
        let file = self.path("swarm.js");
        fs::write(&file, script).unwrap();
        let folder = self.start_script(&file);
        let runner = Runner(folder.clone());
        self.end_turns(&folder, turns);
        self.kill(runner);
        folder
    }
    pub(crate) fn kill(&self, runner: Runner) {
        drop(runner);
        wait_for("the end of the runner", || self.status() == "interrupted");
    }
    fn resume(&self, folder: &Path) -> Output {
        let mut command = self.workflow(&["resume"]);
        let mut resumed = command.arg(folder.file_name().unwrap()).spawn().unwrap();
        let until = Instant::now() + Duration::from_secs(60);
        while resumed.try_wait().unwrap().is_none() {
            if Instant::now() > until {
                resumed.kill().unwrap();
                panic!(
                    "no end: {}",
                    transcript(&resumed.wait_with_output().unwrap())
                );
            }
            thread::sleep(Duration::from_millis(20));
        }
        resumed.wait_with_output().unwrap()
    }
    pub(crate) fn prompts(&self, part: &str) -> usize {
        let sent = self.gateway.requests("prompt.submit");
        sent.iter()
            .filter(|r| r.params["text"].as_str().unwrap().contains(part))
            .count()
    }
    /// End these turns one after the other.
    fn end_turns(&self, folder: &Path, turns: &[(&str, &str)]) {
        for (text, label) in turns {
            let answer = answer(label);
            let answer = answer.as_deref().map_err(String::as_str);
            self.gateway.end_turn(text, answer);
            wait_for(label, || finished(&records(folder), label));
        }
    }
    fn status(&self) -> Value {
        let listed = self.workflow(&["list", "--json"]).output().unwrap();
        assert!(listed.status.success(), "{}", transcript(&listed));
        let rows: Value = serde_json::from_slice(&listed.stdout).unwrap();
        rows[0]["status"].clone()
    }
    fn git(&self, folder: &Path, args: &[&str]) -> String {
        let identity = [
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
        ];
        let mut git = Command::new("git");
        let out = git.arg("-C").arg(folder).args(identity).args(args);
        let out = out.output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", transcript(&out));
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }
    /// The branches of the run's agents, each of which has its folder and its record, and what
    /// the run said about working folders.
    fn copies(&self, folder: &Path) -> (usize, Vec<String>) {
        let refs = ["for-each-ref", "--format=%(refname)", "refs/heads/talaria/"];
        let branches = self.git(&self.path("repo"), &refs).lines().count();
        let names = fs::read_dir(folder.join("worktrees")).unwrap();
        let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let left = names.filter(|name| !name.ends_with(".untouched")).count();
        assert_eq!(left, 2 * branches);
        let said = records(folder).into_iter().filter_map(|record| {
            let message = record["event"]["message"].as_str()?.to_owned();
            message.contains("folder").then_some(message)
        });
        (branches, said.collect())
    }
    fn ended(&self, folder: &Path, execution: usize) -> Ended {
        self.wait_for_outcome(folder);
        let outcome: Value =
            serde_json::from_slice(&fs::read(folder.join("outcome.json")).unwrap()).unwrap();
        assert_eq!(outcome["outcome"], "completed", "{outcome}");
        assert_eq!(self.status(), "completed");
        // Ten turns, each with one session and one prompt, however often the runner started.
        assert_eq!(self.gateway.requests("prompt.submit").len(), 10);
        assert_eq!(self.gateway.requests("session.create").len(), 10);
        Ended {
            board: fs::read(folder.join("board.jsonl")).unwrap(),
            result: outcome["result"].clone(),
            delivered: delivered(&records(folder), execution),
        }
    }
}
pub(crate) fn transcript(output: &Output) -> String {
    format!(
        "{}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn detached_hybrid_dag_and_swarm_run_survives_sigkill_and_resumes_identically() {
    let report = answer("report").unwrap();
    let untouched = Place::new();
    let folder = untouched.start();
    let _runner = Runner(folder.clone());
    untouched.end_turns(&folder, &TURNS);
    untouched.gateway.end_turn("Write the report.", Ok(&report));
    let whole = untouched.ended(&folder, 0);
    assert_eq!(whole.result["found"]["answer"], "A resize draws it again.");
    assert_eq!(whole.result["report"], "Fix the resize.");
    assert_eq!(whole.delivered[4], "@frames frames: failed");
    // Nobody changed anything, so nothing is left and nothing is said.
    assert_eq!(untouched.copies(&folder), (0, vec![]));

    // The same run, killed while a worker and the agent beside the swarm are at work and one
    // worker has already failed.
    let killed = Place::new();
    let folder = killed.start();
    let _runner = Runner(folder.clone());
    killed.end_turns(&folder, &TURNS[..6]);
    // Before its admission is written down, a prompt is sent again with the same submission id.
    // The gateway knows it by that id, but this one would be counted twice here.
    wait_for("eight admitted turns", || {
        let admitted = |record: &&Value| record["t"] == "turn_admitted";
        records(&folder).iter().filter(admitted).count() == 8
    });
    kill_process(pid(&folder).unwrap(), Signal::KILL).unwrap();
    wait_for("the end of the runner", || killed.status() == "interrupted");
    let before = delivered(&records(&folder), 0);
    assert!(!folder.join("outcome.json").exists());

    let id = folder.file_name().unwrap().to_str().unwrap().to_owned();
    let mut command = killed.workflow(&["resume", "--json"]);
    let resumed = command.arg(id).spawn().unwrap();
    killed.end_turns(&folder, &TURNS[6..]);
    killed.gateway.end_turn("Write the report.", Ok(&report));
    let resumed = resumed.wait_with_output().unwrap();
    assert!(resumed.status.success(), "{}", transcript(&resumed));
    let again = killed.ended(&folder, 1);
    // Nobody can tell who was in the worker's session between the two runners.
    let stays = "runner: working folders that stay: @resize resize (unchanged, but not removed \
                 when its turn ended)";
    assert_eq!(killed.copies(&folder), (1, vec![stays.to_owned()]));

    assert_eq!(again.delivered, whole.delivered);
    assert!(whole.delivered.starts_with(&before), "{before:?}");
    assert_eq!(again.result, whole.result);
    assert_eq!(
        String::from_utf8_lossy(&again.board),
        String::from_utf8_lossy(&whole.board)
    );
}

pub(crate) const SWARM: &str =
    "export const meta = {name: 'footer', description: 'Find out why the footer is drawn twice.'};
return await swarm({
  charter: {goal: 'Find out why the footer is drawn twice.', criteria: ['The cause is named.']},
  roles: {
    coordinator: {tools: ['file'], ladder: [['strong']]},
    worker: {tools: ['file', 'terminal'], ladder: [['cheap']]},
  },
});
";

/// A run of [`SWARM`] whose worker is at work, and the worker's folder.
pub(crate) fn with_a_worker(place: &Place) -> (Runner, PathBuf) {
    with_a_worker_of(place, SWARM)
}
pub(crate) fn with_a_worker_of(place: &Place, text: &str) -> (Runner, PathBuf) {
    let script = place.path("swarm.js");
    fs::write(&script, text).unwrap();
    let runner = Runner(place.start_script(&script));
    let first = plan(&[piece("layout")], false, "");
    place.gateway.end_turn("Coordinator turn 1", Ok(&first));
    let worker = || {
        let records = records(&runner.0);
        let mut asked = records.iter().filter(|r| r["t"] == "call_intent");
        let asked = asked.find(|r| r["label"] == "@layout layout")?;
        Some(PathBuf::from(asked["launch"]["cwd"].as_str().unwrap()))
    };
    wait_for("the worker", || place.prompts("You are @layout") == 1);
    let worker = worker().unwrap();
    (runner, worker)
}

/// The worker's folder stays because of a new file. Then a person goes on in its session, has
/// the file taken back, and is still there when the run ends.
#[test]
fn a_folder_that_stayed_after_its_turn_is_there_after_the_run() {
    let place = Place::new();
    let (runner, worker) = with_a_worker(&place);
    let folder = &runner.0;
    fs::write(worker.join("note.txt"), "x").unwrap();
    let found = answer("@layout layout").unwrap();
    place.gateway.end_turn("You are @layout", Ok(&found));
    // The next turn starts after the look at the worker's folder.
    wait_for("the next turn", || place.prompts("Coordinator turn 2") == 1);
    fs::remove_file(worker.join("note.txt")).unwrap();
    ends_with_the_workers_folder(&place, folder, &worker);
}
/// The run ends, says that the worker's folder stays and is unchanged, and leaves it there.
fn ends_with_the_workers_folder(place: &Place, folder: &Path, worker: &Path) {
    let named = plan(&[], true, "A resize draws it again.");
    place.gateway.end_turn("Coordinator turn", Ok(&named));
    wait_for("the outcome", || is_over(folder));
    assert!(worker.join(".git").exists());
    let why = "unchanged, but not removed when its turn ended";
    let line = format!("runner: working folders that stay: @layout layout ({why})");
    assert_eq!(place.copies(folder), (1, vec![line]));
}

/// Hermes answers the end of the worker's session with an error. Somebody may still be in it.
#[test]
fn a_folder_whose_session_hermes_did_not_end_is_named() {
    let place = Place::new();
    let (runner, worker) = with_a_worker(&place);
    let refuse = Behavior::Refuse("internal_error".into());
    place.gateway.set_behavior("session.detach", refuse);
    let found = answer("@layout layout").unwrap();
    place.gateway.end_turn("You are @layout", Ok(&found));
    wait_for("the next turn", || place.prompts("Coordinator turn 2") == 1);
    place
        .gateway
        .set_behavior("session.detach", Behavior::Normal);
    ends_with_the_workers_folder(&place, &runner.0, &worker);
}

/// The Git that deletes a worker's folder is stopped after it deleted a file, and the run goes on.
/// Ctrl+C in the terminal does not stop it: it is in a group of its own. With `lives`, something
/// that it started is still at work, and nobody may put the folder back under its hands.
fn git_is_stopped_while_it_deletes(lives: bool) {
    use std::os::unix::fs::PermissionsExt;
    let place = Place::new();
    let repo = place.path("repo");
    fs::write(repo.join("code.txt"), "1").unwrap();
    place.git(&repo, &["add", "."]);
    place.git(&repo, &["commit", "-q", "-m", "code"]);
    let (runner, worker) = with_a_worker(&place);
    let folder = &runner.0;
    let [bin, group, go, gone] = ["bin", "group", "go", "gone"].map(|name| place.path(name));
    fs::create_dir(&bin).unwrap();
    if !lives {
        fs::write(&go, "").unwrap();
    }
    let script = r#"#!/bin/sh
case " $* " in
*" worktree remove "*".removing ") ;;
*) exec /usr/bin/git "$@" ;;
esac
cd "HERE"
kill -s 0 -- "-$$" && echo own >> group
for last; do :; done
rm "$last/code.txt"
exec 3<&0
(until [ -e go ]; do sleep 0.02; done; exec 3<&-; echo >> gone) > /dev/null 2>&1 &
[ ! -e go ] || wait
exit 130
"#;
    let script = script.replace("HERE", place.temp.path().to_str().unwrap());
    fs::write(bin.join("git"), script).unwrap();
    fs::set_permissions(bin.join("git"), fs::Permissions::from_mode(0o755)).unwrap();
    let found = answer("@layout layout").unwrap();
    place.gateway.end_turn("You are @layout", Ok(&found));
    wait_for("the next turn", || place.prompts("Coordinator turn 2") == 1);
    assert_eq!(fs::read_to_string(&group).unwrap(), "own\n");
    if lives {
        let name = worker.file_name().unwrap().to_str().unwrap();
        let held = worker.with_file_name(format!(".{name}.removing"));
        assert!(held.join(".git").exists() && !worker.exists());
        assert!(!held.join("code.txt").exists());
        fs::write(&go, "").unwrap();
    }
    wait_for("the end of Git", || gone.exists());
    let named = plan(&[], true, "A resize draws it again.");
    place.gateway.end_turn("Coordinator turn", Ok(&named));
    wait_for("the end", || place.status() == "completed");
    assert!(worker.join("code.txt").exists());
    let id = folder.file_name().unwrap().to_str().unwrap();
    let mut join = String::new();
    // The runner holds its lock a little longer.
    wait_for("the end of the runner", || {
        join = transcript(&place.workflow(&["join", id]).output().unwrap());
        !join.contains("is still running")
    });
    assert!(join.contains("nothing to join"), "{join}");
    let saved = place.git(&repo, &["branch", "--list", "*-saved*"]);
    assert_eq!(saved, "");
}
#[test]
fn a_file_that_git_deleted_before_it_was_stopped_is_not_the_workers_deletion() {
    git_is_stopped_while_it_deletes(false);
}
#[test]
fn a_folder_that_git_is_still_deleting_goes_back_at_the_end_of_the_run() {
    git_is_stopped_while_it_deletes(true);
}

/// A worker commits, and then the gateway takes no new session.
#[test]
fn what_a_swarm_keeps_is_said_at_the_end_with_the_reason() {
    let place = Place::new();
    let (runner, worker) = with_a_worker(&place);
    let folder = runner.0.clone();
    let commit = ["commit", "-q", "--allow-empty", "-m", "work"];
    place.git(&worker, &commit);
    let refuse = Behavior::Refuse("session_limit".into());
    place.gateway.set_behavior("session.create", refuse);
    let found = answer("@layout layout").unwrap();
    place.gateway.end_turn("You are @layout", Ok(&found));
    wait_for("the outcome", || is_over(&folder));
    let kept = "@layout layout (1 commit not contained in the source checkout's HEAD)";
    let line = format!("runner: working folders that stay: {kept}");
    let unread = format!("{line}; coordinator #2 (its turn did not finish)");
    assert_eq!(place.copies(&folder), (2, vec![unread]));

    place
        .gateway
        .set_behavior("session.create", Behavior::Normal);
    let named = plan(&[], true, "A resize draws it again.");
    place.gateway.end_turn("Coordinator turn", Ok(&named));
    // The journal says that the run is over a moment before its runner lets go of it.
    let lock = fs::File::open(folder.join("run.lock")).unwrap();
    wait_for("the end of the runner", || lock.try_lock().is_ok());
    drop(lock);
    let resumed = place.resume(&folder);
    let shown = transcript(&resumed);
    assert!(resumed.status.success(), "{shown}");
    assert_eq!(shown.matches(&line).count(), 1, "{shown}");
    let (branches, said) = place.copies(&folder);
    assert_eq!((branches, said.last()), (1, Some(&line)));
}

/// A swarm that goes in circles asks the person. While it waits it has not ended, so no command
/// takes its worktrees, also when the runner was killed in the meantime.
#[test]
fn a_swarm_that_waits_for_the_person_keeps_its_worktrees() {
    let place = Place::new();
    let script = SWARM.replace("  },\n});", "  },\n  budget: {stall: 1},\n});");
    let (runner, worker) = with_a_worker_of(&place, &script);
    let folder = runner.0.clone();
    let id = folder.file_name().unwrap().to_str().unwrap();
    let commit = ["commit", "-q", "--allow-empty", "-m", "work"];
    place.git(&worker, &commit);
    let mut other = piece("other");
    other["worker"] = "@other".into();
    let circles = plan(&[other], false, "");
    place.gateway.end_turn("Coordinator turn 2", Ok(&circles));
    let found = answer("@layout layout").unwrap();
    place.gateway.end_turn("You are @layout", Ok(&found));
    wait_for("the question", || place.status() == "parked");
    let left = place.copies(&folder);
    assert_eq!(left, (1, vec![]));
    let refused = |args: &[&str], why: &str| {
        let said = transcript(&place.workflow(args).output().unwrap());
        assert_eq!(place.copies(&folder), left, "{said}");
        said.contains(why)
    };
    let remove = ["worktrees", "remove", id];
    let force = ["worktrees", "remove", id, "--force"];
    let prune = ["worktrees", "prune", "--apply", "--older-than", "1m"];
    assert!(refused(&remove, "is still running"));
    assert!(refused(&force, "is still running"));
    assert!(refused(&prune, "did not complete (status parked)"));
    kill_process(pid(&folder).unwrap(), Signal::KILL).unwrap();
    wait_for("the end of the runner", || refused(&remove, "is parked"));
    assert!(refused(&prune, "did not complete (status parked)"));

    let asked = records(&folder);
    let asked = asked.iter().find(|r| r["t"] == "host_started").unwrap();
    let key = asked["key"].as_str().unwrap();
    let answer = [
        "resolve",
        id,
        "--key",
        key,
        "--attempt",
        "0",
        "--episode",
        "0",
    ];
    let answer = [&answer[..], &["--resolution", "fail"]].concat();
    let answered = place.workflow(&answer).output().unwrap();
    assert!(answered.status.success(), "{}", transcript(&answered));
    let resumed = transcript(&place.resume(&folder));
    let kept = "@layout layout (1 commit not contained in the source checkout's HEAD)";
    assert!(resumed.contains(kept), "{resumed}");
    assert_eq!(place.copies(&folder).0, 1);
}

/// Nobody edits anything. The agent whose answer is in the goal failed before the swarm, and
/// would answer now: the swarm goes on with the goal it has.
#[test]
fn a_run_whose_swarm_was_built_on_a_failed_agent_can_be_resumed() {
    let place = Place::new();
    let script = SWARM
        .replace(
            "return await swarm",
            "const ctx = await agent('Read the source.', {label: 'source', tier: 'cheap'});\nreturn await swarm",
        )
        .replace("goal: 'Find out why the footer is drawn twice.'", "goal: `Find the cause. ${ctx}`");
    place
        .gateway
        .end_turn("Read the source.", Err("the model was overloaded"));
    let folder = place.killed(
        &script,
        &TURNS[1..5]
            .iter()
            .filter(|(_, l)| *l != "coordinator #2")
            .copied()
            .collect::<Vec<_>>(),
    );
    place.gateway.hold_turns();
    place
        .gateway
        .end_turn("Read the source.", Ok("The footer is in the bottom row."));
    let named = plan(&[], true, "A resize draws it again.");
    place.gateway.end_turn("Coordinator turn", Ok(&named));
    let resumed = place.resume(&folder);
    // The agent that failed still failed, which exit 5 says.
    assert_eq!(resumed.status.code(), Some(5), "{}", transcript(&resumed));
    let outcome: Value =
        serde_json::from_slice(&fs::read(folder.join("outcome.json")).unwrap()).unwrap();
    assert_eq!(outcome["result"]["status"], "done", "{outcome}");
    assert_eq!(place.prompts("Read the source."), 1);
    assert_eq!(place.prompts("You are @"), 2);
}

/// A tier that is gone stops the resume before anything starts. Once it is back, the run goes on.
#[test]
fn a_resume_checks_the_routes_of_an_open_swarm_first() {
    let place = Place::new();
    let folder = place.killed(SWARM, &TURNS[1..3]);
    let table = place.path("config").join("staffing.toml");
    let whole = fs::read_to_string(&table).unwrap();
    let cheap = whole.find("[tiers.cheap]").unwrap();
    let journal = fs::read(folder.join("journal.jsonl")).unwrap();
    let sent = place.gateway.requests("prompt.submit").len();
    for (table_now, tier) in [(&whole[cheap..], "strong"), (&whole[..cheap], "cheap")] {
        fs::write(&table, table_now).unwrap();
        let refused = place.resume(&folder);
        let text = transcript(&refused);
        assert_eq!(refused.status.code(), Some(2), "{text}");
        assert!(text.contains(&format!("tier '{tier}'")), "{text}");
        assert_eq!(place.gateway.requests("prompt.submit").len(), sent);
        assert_eq!(fs::read(folder.join("journal.jsonl")).unwrap(), journal);
    }
    fs::write(&table, whole).unwrap();
    let frames = answer("@frames frames").unwrap_err();
    place.gateway.end_turn("You are @frames", Err(&frames));
    let named = plan(&[], true, "A resize draws it again.");
    place.gateway.end_turn("Coordinator turn", Ok(&named));
    let resumed = place.resume(&folder);
    assert!(resumed.status.success(), "{}", transcript(&resumed));
}

/// What the person tells a running swarm is in the next brief of its reader, and the command says
/// who that is and when.
#[test]
fn a_note_from_the_command_line_is_in_the_next_brief() {
    let place = Place::new();
    let (runner, _) = with_a_worker(&place);
    let folder = runner.0.clone();
    let id = folder.file_name().unwrap().to_str().unwrap();
    let note = |args: &[&str]| {
        let said = place.workflow(&[&["note", id], args].concat());
        let said = { said }.output().unwrap();
        (said.status.code().unwrap(), transcript(&said))
    };
    let (code, said) = note(&["Look at\nthe resize path."]);
    assert_eq!(code, 0, "{said}");
    assert!(
        said.contains("The coordinator reads it in its next turn."),
        "{said}"
    );
    let (code, said) = note(&["--json", "--to", "@layout", "Be brief."]);
    assert_eq!(code, 0, "{said}");
    let line = said.lines().find(|line| line.starts_with('{')).unwrap();
    let line: Value = serde_json::from_str(line).unwrap();
    assert_eq!(
        (&line["to"], &line["state"]),
        (&json!("@layout"), &json!("taken"))
    );
    assert!(said.contains("only if it gets more work"), "{said}");
    for (args, code, why) in [
        (
            &["--to", "@nobody", "Hello."][..],
            1,
            "Nobody in this swarm is called @nobody.",
        ),
        (
            &["--to", "verifier", "Hello."],
            2,
            "goes by the criteria alone",
        ),
        (&["\u{1b}"], 2, "the note is empty"),
    ] {
        let said = note(args);
        assert!(said.0 == code && said.1.contains(why), "{args:?}: {said:?}");
    }
    let found = answer("@layout layout").unwrap();
    place.gateway.end_turn("You are @layout", Ok(&found));
    wait_for("the brief", || {
        place.prompts("> Look at\n> the resize path.") == 1
    });
    place
        .gateway
        .end_turn("Coordinator turn 2", Ok(&plan(&[], true, "Seen.")));
    place.wait_for_outcome(&folder);
    let outcome = fs::read_to_string(folder.join("outcome.json")).unwrap();
    assert!(
        outcome.contains("notes_not_read") && outcome.contains("Be brief."),
        "{outcome}"
    );
    let late = note(&["Hello."]);
    assert!(late.0 == 1 && late.1.contains("is over"), "{late:?}");
}

/// The command names the piece, so it asks nothing. It says what became of the piece, and why there
/// is nothing to stop.
#[test]
fn a_piece_is_stopped_from_the_command_line() {
    let place = Place::new();
    let (runner, _) = with_a_worker(&place);
    let folder = runner.0.clone();
    let id = folder.file_name().unwrap().to_str().unwrap();
    let stop = |args: &[&str]| {
        let said = place.workflow(&[&["stop-piece", id], args].concat());
        let said = { said }.output().unwrap();
        (said.status.code().unwrap(), transcript(&said))
    };
    let nobody = stop(&["colour"]);
    assert!(
        nobody.0 == 1 && nobody.1.contains("There are: layout."),
        "{nobody:?}"
    );
    // This gateway ends a turn only when the test says so.
    let (code, said) = std::thread::scope(|scope| {
        let stops = scope.spawn(|| stop(&["layout", "--json"]));
        wait_for("the stop", || {
            let records = records(&folder);
            records
                .iter()
                .any(|one| one.to_string().contains("swarm_stop"))
        });
        place
            .gateway
            .end_turn("You are @layout", Err("interrupted"));
        stops.join().unwrap()
    });
    assert_eq!(code, 0, "{said}");
    let line = said.lines().find(|line| line.starts_with('{')).unwrap();
    let line: Value = serde_json::from_str(line).unwrap();
    assert_eq!(
        (&line["piece"], &line["state"]),
        (&json!("layout"), &json!("stopped"))
    );
    let again = stop(&["layout"]);
    assert!(
        again.0 == 1 && again.1.contains("has ended already"),
        "{again:?}"
    );
    wait_for("the brief", || place.prompts("stopped by the person") == 1);
    place
        .gateway
        .end_turn("Coordinator turn 2", Ok(&plan(&[], true, "Seen.")));
    place.wait_for_outcome(&folder);
    let outcome: Value =
        serde_json::from_str(&fs::read_to_string(folder.join("outcome.json")).unwrap()).unwrap();
    assert_eq!(outcome["result"]["pieces"][0]["outcome"], "stopped");
    let late = stop(&["layout"]);
    assert!(late.0 == 1, "{late:?}");
}

/// Without a terminal the command says what it would mean, and only the revision that it names
/// raises anything.
#[test]
fn the_limits_are_raised_from_the_command_line() {
    let place = Place::new();
    let (runner, _) = with_a_worker(&place);
    let folder = runner.0.clone();
    let id = folder.file_name().unwrap().to_str().unwrap();
    let raise = |args: &[&str]| {
        let said = place.workflow(&[&["raise", id], args].concat());
        let said = { said }.output().unwrap();
        (said.status.code().unwrap(), transcript(&said))
    };
    assert_eq!(raise(&[]).0, 2);
    let (code, said) = raise(&["--turns", "1"]);
    assert!(code == 1 && said.contains("can only go up"), "{said}");
    let (code, said) = raise(&["--turns", "90"]);
    assert_eq!(code, 2, "{said}");
    assert!(
        said.contains("90 turns") && said.contains("Nothing is raised yet"),
        "{said}"
    );
    let line = said
        .lines()
        .find_map(|line| line.strip_prefix("Revision: "));
    let revision = line.unwrap();
    // It is a revision of these numbers and no others.
    let (code, said) = raise(&["--turns", "91", "--charter-revision", revision]);
    assert!(code == 1 && said.contains("Nothing was raised"), "{said}");
    assert!(said.contains("\nRevision: "), "on its own line: {said}");
    let (code, said) = raise(&["--turns", "90", "--charter-revision", revision, "--json"]);
    assert_eq!(code, 0, "{said}");
    let line = said.lines().find(|line| line.starts_with('{')).unwrap();
    let line: Value = serde_json::from_str(line).unwrap();
    assert_eq!(
        (&line["state"], &line["to"]["turns"]),
        (&json!("raised"), &json!(90))
    );
    let (code, said) = raise(&["--turns", "90", "--charter-revision", revision]);
    assert!(code == 1 && said.contains("turns are at 90 now"), "{said}");
}

/// The workers of this swarm have one step, so there is nothing to choose, and the command says so.
#[test]
fn a_piece_without_another_step_stays_where_it_is() {
    let place = Place::new();
    let (runner, _) = with_a_worker(&place);
    let id = runner.0.file_name().unwrap().to_str().unwrap();
    let step = |args: &[&str]| {
        let said = place.workflow(&[&["step", id], args].concat());
        let said = { said }.output().unwrap();
        (said.status.code().unwrap(), transcript(&said))
    };
    let (code, said) = step(&["layout", "2"]);
    assert!(
        code == 1 && said.contains("only one step for the workers"),
        "{said}"
    );
    assert_eq!(step(&["layout", "high"]).0, 2);
}

/// The revision that the command names moves the piece, and it names no other move.
#[test]
fn a_piece_is_moved_from_the_command_line() {
    let place = Place::new();
    let text = SWARM.replace("[['cheap']]", "[['cheap'], ['strong']]");
    let (runner, _) = with_a_worker_of(&place, &text);
    let id = runner.0.file_name().unwrap().to_str().unwrap();
    let step = |args: &[&str]| {
        let said = place.workflow(&[&["step", id, "layout"], args].concat());
        let said = { said }.output().unwrap();
        (said.status.code().unwrap(), transcript(&said))
    };
    let (code, said) = step(&["2"]);
    assert_eq!(code, 2, "{said}");
    assert!(
        said.contains("counts only if the piece gets another turn"),
        "{said}"
    );
    let revision = said
        .lines()
        .find_map(|line| line.strip_prefix("Revision: "));
    let revision = revision.unwrap();
    let (code, said) = step(&[
        "2",
        "--charter-revision",
        &revision.replace(&revision[..1], "x"),
    ]);
    assert!(code == 1 && said.contains("Nothing was moved"), "{said}");
    assert!(said.contains("\nRevision: "), "on its own line: {said}");
    let (code, said) = step(&["2", "--charter-revision", revision, "--json"]);
    assert_eq!(code, 0, "{said}");
    let line = said.lines().find(|line| line.starts_with('{')).unwrap();
    let line: Value = serde_json::from_str(line).unwrap();
    assert_eq!((&line["state"], &line["to"]), (&json!("moved"), &json!(2)));
    let (code, said) = step(&["2", "--charter-revision", revision]);
    assert!(code == 1 && said.contains("on step 2 already"), "{said}");
}
