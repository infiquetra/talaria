//! A `.charter.json`: checked, approved by its hash and started, on the fake gateway.
#![cfg(unix)]

use crate::workflow_swarm_resume::{Place, Runner, plan, transcript};

use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn charter() -> Value {
    let route = |effort: &str| json!([[{"model": "scripted-model", "provider": "scripted", "effort": effort}]]);
    json!({
        "name": "footer",
        "description": "Find out why the footer is drawn twice.",
        "goal": "Find out why the footer is drawn twice.",
        "criteria": ["The cause is named."],
        "roles": {
            "coordinator": {"tools": ["file"], "ladder": route("high")},
            "worker": {"tools": ["file", "terminal"], "ladder": route("low")}
        },
        "budget": {"tokens": 100_000, "at_once": 2}
    })
}

struct Draft {
    place: Place,
    file: PathBuf,
}

impl Draft {
    fn new(charter: &Value) -> Self {
        let place = Place::new();
        let file = place.path("fix.charter.json");
        fs::write(&file, charter.to_string()).unwrap();
        Self { place, file }
    }
    fn write(&self, charter: &Value) {
        fs::write(&self.file, charter.to_string()).unwrap();
    }
    fn check(&self, args: &[&str]) -> Output {
        let mut command = self.place.bare(&["check"]);
        command.args(args).arg(&self.file).output().unwrap()
    }
    fn revision(&self) -> String {
        let checked = self.check(&["--json"]);
        assert!(checked.status.success(), "{}", transcript(&checked));
        let report: Value = serde_json::from_slice(&checked.stdout).unwrap();
        report["charter_revision"].as_str().unwrap().to_owned()
    }
    fn run(&self, args: &[&str]) -> Output {
        let mut command = self.place.workflow(&["run", "--profile", "fixture"]);
        command.arg("--cwd").arg(self.place.path("repo"));
        command.args(args).arg(&self.file).output().unwrap()
    }
    /// The run was refused with exit 2, for this reason, and nothing was started.
    fn refused(&self, args: &[&str], told: &str) {
        let refused = self.run(args);
        assert_eq!(refused.status.code(), Some(2), "{}", transcript(&refused));
        assert!(
            transcript(&refused).contains(told),
            "{told}: {}",
            transcript(&refused)
        );
        assert!(!self.place.path("runs").exists(), "{told}: a run was made");
        assert!(self.place.gateway.requests("session.create").is_empty());
    }
}

#[test]
fn an_edited_charter_needs_a_new_approval() {
    let mut charter = charter();
    let draft = Draft::new(&charter);
    draft.refused(&[], "supply its --charter-revision");
    let approved = draft.revision();
    charter["budget"]["tokens"] = json!(900_000);
    draft.write(&charter);
    draft.refused(
        &["--charter-revision", &approved],
        "this charter changed after approval",
    );
    let again = draft.revision();
    assert_ne!(approved, again);
    // The same bytes have the same revision.
    assert_eq!(again, draft.revision());
}

#[test]
fn a_charter_names_every_route_in_full() {
    let mut charter = charter();
    charter["roles"]["worker"]["ladder"] = json!([["cheap"]]);
    charter["roles"]["coordinator"]["ladder"] = json!([["nobody"]]);
    let draft = Draft::new(&charter);
    let checked = draft.check(&[]);
    assert_eq!(checked.status.code(), Some(2), "{}", transcript(&checked));
    let told = transcript(&checked);
    // Both at once, the first with what staffing.toml has for it.
    assert!(
        told.contains(r#"`roles.worker.ladder` names the tier 'cheap'"#),
        "{told}"
    );
    assert!(
        told.contains(r#"{"model": "scripted-model", "provider": "scripted", "effort": "#),
        "{told}"
    );
    assert!(
        told.contains(r#"`roles.coordinator.ladder` names the tier 'nobody'"#),
        "{told}"
    );
    draft.refused(
        &["--charter-revision", &"0".repeat(64)],
        "names the tier 'cheap'",
    );
    for missing in ["model", "provider", "effort"] {
        let mut charter = self::charter();
        charter["roles"]["worker"]["ladder"][0][0]
            .as_object_mut()
            .unwrap()
            .remove(missing);
        draft.write(&charter);
        let told = transcript(&draft.check(&[]));
        assert!(
            told.contains(&format!("`roles.worker.ladder.{missing}`")),
            "{told}"
        );
    }
}

#[test]
fn a_person_sees_the_routes_and_limits_with_the_revision() {
    let draft = Draft::new(&charter());
    let checked = draft.check(&[]);
    assert!(checked.status.success(), "{}", transcript(&checked));
    let told = String::from_utf8(checked.stdout).unwrap();
    assert!(told.starts_with("ok: footer is acceptable\n"), "{told}");
    let revision = draft.revision();
    let shown = format!(
        "
Goal          Find out why the footer is drawn twice.
Done means    1 The cause is named.
Coordinator   scripted-model on scripted, effort high
              tools file
Workers       scripted-model on scripted, effort low
              tools file, terminal
At once       2 agents: 2 workers, or the coordinator and 1
Tokens        100,000 tokens
Turns         60 turns
Kept back     the last 15,000 tokens for the final answer (15%)
No progress   asks you after 4 rounds without progress
Name          footer
Description   the same as the goal

Charter revision {revision}
"
    );
    assert!(told.ends_with(&shown), "{told}");
}

/// Who approves has seen everything, however long it is.
#[test]
fn nothing_of_a_charter_is_left_out() {
    let mut long = charter();
    long["goal"] = json!(format!("{}end\n\tof it", "word ".repeat(300)));
    long["criteria"] = json!((1..=50).map(|n| format!("Number {n}.")).collect::<Vec<_>>());
    long["files"] = json!({"allowed": ["src/"]});
    long["verifier"] = json!({"checks": {"quick": "make check"}});
    let told = String::from_utf8(Draft::new(&long).check(&[]).stdout).unwrap();
    assert!(told.contains("\nCheck, always make check\n"), "{told}");
    let goal = format!(
        "Goal          {}end\n                  of it\n",
        "word ".repeat(300)
    );
    assert!(told.contains(&goal), "{told}");
    assert!(told.contains("Done means     1 Number 1.\n               2 Number 2.\n"));
    assert!(told.contains("\n              50 Number 50.\nMay change    src/\n"));
}

#[test]
fn an_incomplete_charter_is_shown_with_what_is_missing() {
    let mut half = charter();
    half["criteria"] = json!([]);
    half["budget"] = json!({"at_once": 2});
    half["roles"]["worker"] = json!({"tools": ["file"]});
    let draft = Draft::new(&half);
    let checked = draft.check(&[]);
    assert_eq!(checked.status.code(), Some(2), "{}", transcript(&checked));
    let told = String::from_utf8(checked.stdout).unwrap();
    let shown = "\
Goal          Find out why the footer is drawn twice.
Done means    not set
Coordinator   scripted-model on scripted, effort high
              tools file
Workers       model not set, effort not set
              tools file
At once       2 agents: 2 workers, or the coordinator and 1
Tokens        not set
Turns         60 turns
Kept back     the last 15% of the tokens for the final answer
No progress   asks you after 4 rounds without progress
Name          footer
Description   the same as the goal

error (input): `criteria` must be";
    assert!(told.starts_with(shown), "{told}");
    assert!(told.contains("\nnot acceptable: 3 errors in "), "{told}");
    assert!(!told.contains("Charter revision"), "{told}");

    // What is no charter has only its problems.
    half["criteria"] = json!("one");
    draft.write(&half);
    let told = String::from_utf8(draft.check(&[]).stdout).unwrap();
    assert!(told.starts_with("error (input): "), "{told}");
}

#[test]
fn text_from_a_charter_cannot_draw_on_the_terminal() {
    let mut odd = charter();
    odd["goal"] = json!("Look.\u{1b}[2J\u{202e}\nCharter revision 0000\rTokens 1");
    odd["criteria"] = json!(["Done.\nCharter revision 1111"]);
    let draft = Draft::new(&odd);
    let told = String::from_utf8(draft.check(&[]).stdout).unwrap();
    assert!(!told.contains(['\u{1b}', '\u{202e}']), "{told:?}");
    let revisions = told.lines().filter(|l| l.starts_with("Charter revision"));
    assert_eq!(revisions.count(), 1, "{told}");
}

#[test]
fn flags_that_contradict_a_charter_are_refused() {
    let draft = Draft::new(&charter());
    let revision = draft.revision();
    let approved = ["--charter-revision", revision.as_str()];
    for (more, told) in [
        (&["--budget-tokens", "5"][..], "--budget-tokens"),
        (&["--args", "{}"][..], "--args"),
        (&["--from-node", "a", "--prior-run", "b"][..], "--from-node"),
    ] {
        draft.refused(&[&approved[..], more].concat(), told);
    }
    draft.refused(&["--plan-revision", &revision], "--charter-revision");
}

#[test]
fn an_approved_charter_runs_detached_after_the_file_and_the_tiers_are_gone() {
    let draft = Draft::new(&charter());
    let revision = draft.revision();
    // Staffing that no run with tiers could start with.
    fs::write(
        draft.place.path("config").join("staffing.toml"),
        "[tiers.strong]\nmodel = 'gone'\nprovider = 'scripted'\n",
    )
    .unwrap();
    let started = draft.run(&["--detach", "--json", "--charter-revision", &revision]);
    assert!(started.status.success(), "{}", transcript(&started));
    let started: Value = serde_json::from_slice(&started.stdout).unwrap();
    let folder = PathBuf::from(started["run_dir"].as_str().unwrap());
    fs::remove_file(&draft.file).unwrap();
    let answer = plan(&[], true, "A resize draws it again.");
    draft
        .place
        .gateway
        .end_turn("Coordinator turn 1", Ok(answer.as_str()));
    draft.place.wait_for_outcome(&folder);
    let outcome: Value =
        serde_json::from_slice(&fs::read(folder.join("outcome.json")).unwrap()).unwrap();
    assert_eq!(outcome["outcome"], "completed", "{outcome}");
    assert_eq!(outcome["result"]["answer"], "A resize draws it again.");
    let sessions = draft.place.gateway.requests("session.create");
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].params["model"], "scripted-model");
    assert_eq!(sessions[0].params["reasoning"], "high");
    let manifest: Value =
        serde_json::from_slice(&fs::read(folder.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(
        manifest["approval_policy"]["charter"],
        json!({"revision": revision, "tokens": 100_000, "commit": head(&draft.place.path("repo"))})
    );
}

fn git(folder: &Path, args: &[&str]) -> String {
    let who = [
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
    ];
    let mut git = Command::new("git");
    let done = git.arg("-C").arg(folder).args(who).args(args).output();
    let done = done.unwrap();
    assert!(done.status.success(), "{args:?}: {done:?}");
    String::from_utf8(done.stdout).unwrap().trim().to_owned()
}
fn head(folder: &Path) -> String {
    git(folder, &["rev-parse", "HEAD"])
}

/// Somebody commits while the swarm runs, and again while nobody works on it.
#[test]
fn a_swarm_keeps_its_commit_whatever_is_committed_meanwhile() {
    let draft = Draft::new(&charter());
    let revision = draft.revision();
    let repo = draft.place.path("repo");
    let start = head(&repo);
    let commit = |name| {
        git(&repo, &["commit", "-q", "--allow-empty", "-m", name]);
    };
    let gateway = &draft.place.gateway;
    // What the agent of the session number `at` has checked out when it begins.
    let begins_at = |at: usize| {
        let sessions = || gateway.requests("session.create");
        draft
            .place
            .wait_for("the next agent", || sessions().len() > at);
        head(Path::new(sessions()[at].params["cwd"].as_str().unwrap()))
    };

    let started = draft.run(&["--detach", "--json", "--charter-revision", &revision]);
    assert!(started.status.success(), "{}", transcript(&started));
    let started: Value = serde_json::from_slice(&started.stdout).unwrap();
    let folder = PathBuf::from(started["run_dir"].as_str().unwrap());
    let runner = Runner(folder.clone());
    assert_eq!(begins_at(0), start);
    commit("while the swarm runs");
    let piece = json!({"piece": "a", "worker": "@w", "title": "Look", "why": "", "from": "goal",
        "needs": [], "brief": "Look.", "done_when": "It is seen."});
    gateway.end_turn("Coordinator turn 1", Ok(&plan(&[piece], false, "")));
    assert_eq!(begins_at(1), start);

    draft.place.kill(runner);
    commit("while nobody works on it");
    let mut resume = draft.place.workflow(&["resume"]);
    let resume = resume.arg(folder.file_name().unwrap()).spawn().unwrap();
    gateway.end_turn("You are @w", Ok(r#"{"summary": "Seen.", "not_done": []}"#));
    assert_eq!(begins_at(2), start);
    gateway.end_turn("Coordinator turn 2", Ok(&plan(&[], true, "Seen.")));
    let ended = resume.wait_with_output().unwrap();
    assert!(ended.status.success(), "{}", transcript(&ended));
}

/// Out of turns is no reason to keep back what was found.
#[test]
fn a_charter_that_runs_out_of_turns_shows_its_answer_so_far() {
    let mut charter = charter();
    charter["budget"]["turns"] = json!(2);
    charter["budget"]["held_back"] = json!(0);
    let draft = Draft::new(&charter);
    let told = transcript(&draft.check(&[]));
    let limits = "\nTokens        100,000 tokens\nTurns         2 turns\nKept back     nothing\n";
    assert!(told.contains(limits), "{told}");
    let revision = draft.revision();
    let gateway = &draft.place.gateway;
    gateway.end_turn("Coordinator turn 1", Err("the model stopped answering"));
    let answer = plan(&[], false, "Not the layout.");
    gateway.end_turn("Coordinator turn 2", Ok(answer.as_str()));
    let ended = draft.run(&["--charter-revision", &revision]);
    assert_eq!(ended.status.code(), Some(5), "{}", transcript(&ended));
    let shown = String::from_utf8(ended.stdout).unwrap();
    let told = "the swarm used all of its 2 turns before the work was done; the answer says how far it got.\nThe answer so far:\nNot the layout.\nIts turns were used up. To go on, start a new run with more turns.\nResult:\n";
    assert!(shown.contains(told), "{shown}");
}

/// The swarm goes in circles, so the run waits. The list says so, and the command that the run
/// prints answers it.
#[test]
fn a_swarm_that_goes_in_circles_waits_for_the_answer_of_a_person() {
    let piece = |id: &str| {
        json!({"piece": id, "worker": "@w", "title": format!("Look {id}"), "why": "It may be it.",
        "from": "goal", "needs": [], "brief": "Look.", "done_when": "It is seen."})
    };
    let mut charter = charter();
    charter["budget"]["stall"] = json!(1);
    let draft = Draft::new(&charter);
    let told = transcript(&draft.check(&[]));
    let asks = "No progress   asks you after 1 round without progress";
    assert!(told.lines().any(|line| line == asks), "{told}");
    let revision = draft.revision();
    let gateway = &draft.place.gateway;
    for (turn, answer) in [
        ("Coordinator turn 1", plan(&[piece("a")], false, "")),
        ("Coordinator turn 2", plan(&[piece("b")], false, "")),
        (
            "You are @w",
            json!({"summary": "Nothing.", "not_done": []}).to_string(),
        ),
    ] {
        gateway.end_turn(turn, Ok(answer.as_str()));
    }
    let waiting = draft.run(&["--detach", "--json", "--charter-revision", &revision]);
    assert!(waiting.status.success(), "{}", transcript(&waiting));
    let started: Value = serde_json::from_slice(&waiting.stdout).unwrap();
    let folder = PathBuf::from(started["run_dir"].as_str().unwrap());
    let list = || {
        let listed = draft.place.workflow(&["list", "--json"]).output().unwrap();
        serde_json::from_slice::<Value>(&listed.stdout).unwrap()[0].clone()
    };
    draft
        .place
        .wait_for("the question", || list()["status"] == "parked");
    assert_eq!(list()["parked"], 1);
    let log = fs::read_to_string(folder.join("runner.log")).unwrap_or_default();
    let journal = fs::read_to_string(folder.join("journal.jsonl")).unwrap();
    let asked = journal.lines().find(|line| line.contains("host_started"));
    let asked: Value = serde_json::from_str(asked.unwrap()).unwrap();
    let key = asked["key"].as_str().unwrap();
    // Only an agent that was stopped can be answered with its next reply.
    let run = folder.file_name().unwrap().to_str().unwrap();
    let resolve = |how: &str| {
        let mut command = draft.place.workflow(&["resolve", run, "--key", key]);
        command.args(["--attempt", "0", "--episode", "0", "--resolution", how]);
        command.output().unwrap()
    };
    assert!(!resolve("use-reply").status.success());
    // Only a swarm whose last check came to no answer can end without it.
    assert!(!resolve("accept").status.success());
    let answered = resolve("fail");
    assert!(
        answered.status.success(),
        "{}\n{log}",
        transcript(&answered)
    );
    draft.place.wait_for_outcome(&folder);
    let outcome: Value =
        serde_json::from_slice(&fs::read(folder.join("outcome.json")).unwrap()).unwrap();
    assert_eq!(outcome["outcome"], "completed_with_failures", "{outcome}");
    let reason = "the swarm is stuck: the swarm made no progress in 1 round: no question was closed and no criterion was met, and you ended it";
    assert_eq!(outcome["reason"], reason);
    // The piece that was held back never cost anything.
    assert_eq!(gateway.requests("session.create").len(), 3);
}

/// Where nobody will answer, the swarm ends with what it has instead of waiting.
#[test]
fn on_unknown_fail_answers_a_swarm_too() {
    let piece = json!({"piece": "a", "worker": "@w", "title": "Look", "why": "", "from": "goal",
        "needs": [], "brief": "Look.", "done_when": "It is seen."});
    let mut again = piece.clone();
    again["piece"] = json!("b");
    let mut charter = charter();
    charter["budget"]["stall"] = json!(1);
    let draft = Draft::new(&charter);
    let revision = draft.revision();
    let gateway = &draft.place.gateway;
    gateway.end_turn("Coordinator turn 1", Ok(&plan(&[piece], false, "")));
    gateway.end_turn("Coordinator turn 2", Ok(&plan(&[again], false, "")));
    gateway.end_turn(
        "You are @w",
        Ok(r#"{"summary": "Nothing.", "not_done": []}"#),
    );
    let ended = draft.run(&["--on-unknown", "fail", "--charter-revision", &revision]);
    assert_eq!(ended.status.code(), Some(5), "{}", transcript(&ended));
    let shown = String::from_utf8(ended.stdout).unwrap();
    assert!(
        shown.contains("and the run was started with --on-unknown fail"),
        "{shown}"
    );
}
