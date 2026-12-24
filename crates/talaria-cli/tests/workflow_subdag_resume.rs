//! Exercise Hivecode plan approval and subgraph resume through the ordinary workflow command.

#[path = "../../talaria-app/tests/support/mock_gateway.rs"]
mod mock_gateway;
mod support;

use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Output},
    time::Duration,
};

use mock_gateway::{HeadlessScenario, StandaloneGateway};
use serde_json::{Value, json};

const LIMIT: Duration = Duration::from_secs(60);
const PRIOR_A: &str = "prior-A-source";
const PRIOR_C: &str = "prior-C-review";
const NEW_B: &str = "new-B-review";
const NEW_D: &str = "new-D-summary";
const FRESH_A: &str = "fresh-A-source";
const FRESH_C: &str = "fresh-C-review";

struct Diamond {
    gateway: StandaloneGateway,
    home: tempfile::TempDir,
    plan: Value,
}

impl Diamond {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let gateway = StandaloneGateway::start(home.path());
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
        let roster: Value = serde_json::from_str(include_str!("data/runner/roster.json")).unwrap();
        gateway.set_model_options(roster.clone(), roster);
        gateway.set_create_refusal_efforts(&["high"]);
        let node = |id: &str, prompt: &str, effort: &str, depends_on: &[&str]| {
            json!({
                "id": id, "title": format!("Assignment {id}"),
                "prompt": prompt, "expected_result": "Return one line",
                "model": "scripted-model", "provider": "scripted", "effort": effort,
                "toolsets": ["todo"], "depends_on": depends_on
            })
        };
        let plan = json!({
            "name": "diamond",
            "description": "Prepare a source, review it twice, and combine the reviews",
            "nodes": [
                node("A", "Prepare the source", "medium", &[]),
                node("B", "Write the first review", "high", &["A"]),
                node("C", "Write the independent review", "medium", &["A"]),
                node("D", "Combine the reviews", "medium", &["B", "C"]),
            ]
        });
        Self {
            gateway,
            home,
            plan,
        }
    }

    fn runs(&self) -> PathBuf {
        self.home.path().join("runs")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = support::talaria(args, self.home.path());
        command
            .env("TALARIA_CONFIG_DIR", self.home.path().join("config"))
            .arg("--runs-dir")
            .arg(self.runs());
        command
    }

    fn run(&self, revision: Option<&str>, prior_run: Option<&str>) -> Output {
        self.run_from(revision, prior_run.map(|id| ("B", id)))
    }

    fn run_from(&self, revision: Option<&str>, from: Option<(&str, &str)>) -> Output {
        let mut command = self.command(&["workflow", "run", "--json", "--profile", "fixture"]);
        command.arg(self.home.path().join("diamond.plan.json"));
        if let Some(revision) = revision {
            command.args(["--plan-revision", revision]);
        }
        if let Some((node, prior_run)) = from {
            command.args(["--from-node", node, "--prior-run", prior_run]);
        }
        support::captured(command, LIMIT)
    }

    fn save(&self) -> String {
        let bytes = serde_json::to_vec_pretty(&self.plan).unwrap();
        fs::write(self.home.path().join("diamond.plan.json"), &bytes).unwrap();
        talaria_workflow::hivecode_plan::revision(&bytes)
    }

    fn edit_b(&mut self) -> String {
        self.plan["nodes"][1]["prompt"] = json!("Write the revised first review");
        self.plan["nodes"][1]["effort"] = json!("medium");
        self.save()
    }

    fn queue_reply(&self, number: usize, text: &str) {
        // Every successful create in this fixture accepts exactly one submission.
        self.queue_reply_for(number, number, text);
    }

    fn queue_reply_for(&self, session: usize, number: usize, text: &str) {
        let session = format!("local-session-{session}");
        let admission = format!("adm-{number}");
        self.gateway.push_matched_result(
            "prompt.receipt",
            json!({"session_id": session, "admission_id": admission, "include_result": true}),
            json!({
                "admission_id": admission,
                "ref": {"session_id": session, "profile_id": "fixture"},
                "sequence": number, "status": "terminal", "outcome": "completed",
                "authority_epoch": 1, "execution_generation": 1,
                "result": {
                    "completed": true, "failed": false, "turn_exit_reason": "completed",
                    "final_response": text
                },
            }),
        );
    }

    fn prompts(&self) -> Vec<String> {
        self.gateway
            .requests("prompt.submit")
            .into_iter()
            .map(|request| request.params["text"].as_str().unwrap().to_owned())
            .collect()
    }

    fn queue_full_rerun(&self) {
        self.queue_reply(3, FRESH_A);
        // B and C start together. The gateway numbers sessions and submissions separately, so
        // the first session may make the second submission. The submission decides the reply.
        for session in [4, 5] {
            self.queue_reply_for(session, 4, NEW_B);
            self.queue_reply_for(session, 5, FRESH_C);
        }
        self.queue_reply(6, NEW_D);
    }

    fn dispatches(&self) -> (usize, usize) {
        (
            self.gateway.requests("session.create").len(),
            self.gateway.requests("prompt.submit").len(),
        )
    }

    fn failed_run(&self) -> (String, String) {
        self.queue_reply(1, PRIOR_A);
        self.queue_reply(2, PRIOR_C);
        let revision = self.save();
        let first = self.run(Some(&revision), None);
        assert!(!first.status.success(), "{}", transcript(&first));
        let finished = finished(&first);
        let prior_run = finished["run_id"].as_str().unwrap().to_owned();
        assert_eq!(self.dispatches(), (3, 2), "{}", transcript(&first));
        let prompts = self.prompts();
        assert!(prompts[0].starts_with("Prepare the source"));
        assert!(prompts[1].starts_with("Write the independent review"));
        assert!(prompts[1].contains(PRIOR_A), "{prompts:?}");
        let journal = self.journal(&prior_run);
        assert_eq!(outcome(&journal, "A")["value"], PRIOR_A);
        assert_eq!(outcome(&journal, "B")["kind"], "failed");
        assert_eq!(outcome(&journal, "C")["value"], PRIOR_C);
        assert!(!journal.iter().any(|row| row["label"] == "Assignment D"));
        (prior_run, revision)
    }

    fn journal(&self, run_id: &str) -> Vec<Value> {
        let text = fs::read_to_string(self.runs().join(run_id).join("journal.jsonl")).unwrap();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    /// Preserve the manifest and call history fields that preceded resume evidence.
    /// The completed outputs are still readable by the ordinary workflow result command.
    fn make_prior_run_legacy(&self, run_id: &str) {
        let folder = self.runs().join(run_id);
        let mut manifest: Value =
            serde_json::from_slice(&fs::read(folder.join("manifest.json")).unwrap()).unwrap();
        keep_fields(
            &mut manifest,
            "v run_id created_at_ms workflow args started_at_ms seed profile on_unknown \
             talaria_version talaria_commit talaria_tree hermes roster approval_policy",
        );
        keep_fields(&mut manifest["workflow"], "name script_sha256");
        manifest["args"] = json!({"hivecode_plan": self.plan});
        keep_fields(
            &mut manifest["approval_policy"],
            "mode source hivecode_plan",
        );
        let records = self.journal(run_id);
        let original = self.home.path().join("original-run");
        fs::rename(&folder, &original).unwrap();
        fs::create_dir(&folder).unwrap();
        fs::File::create(folder.join("run.lock")).unwrap();
        let script = format!(
            "{}.js",
            manifest["workflow"]["script_sha256"].as_str().unwrap()
        );
        fs::create_dir(folder.join("scripts")).unwrap();
        fs::copy(
            original.join("scripts").join(&script),
            folder.join("scripts").join(&script),
        )
        .unwrap();
        fs::copy(original.join("launch.json"), folder.join("launch.json")).unwrap();
        fs::write(
            folder.join("manifest.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();

        let mut journal = fs::File::create(folder.join("journal.jsonl")).unwrap();
        let mut seq = 0;
        for mut row in records {
            let fields = match row["t"].as_str().unwrap() {
                "run_started" => "flight_id run_id script_sha256",
                "call_intent" => {
                    keep_fields(&mut row["call_id"], "digest occurrence");
                    "key attempt call_id label phase workflow_path launch request_id report_baseline"
                }
                "session_bound" => "key attempt session_id stored_session_id",
                "turn_intent" => "key attempt turn submission_id text",
                "turn_admitted" => {
                    "key attempt turn admission_id status outcome execution_generation authority_epoch"
                }
                "turn_settled" => {
                    "key attempt turn admission_id outcome final_text result_meta usage"
                }
                "call_finished" => {
                    keep_fields(&mut row["outcome"], "kind value cut_short reason");
                    "key attempt outcome turns"
                }
                "run_finished" => {
                    keep_fields(
                        &mut row["summary"],
                        "completed failed skipped parked unfinished refused stopped",
                    );
                    "outcome summary"
                }
                _ => continue,
            };
            keep_fields(&mut row, &format!("v seq at_ms t {fields}"));
            seq += 1;
            row["seq"] = json!(seq);
            writeln!(journal, "{row}").unwrap();
        }
    }
}

fn keep_fields(value: &mut Value, names: &str) {
    value
        .as_object_mut()
        .unwrap()
        .retain(|key, _| names.split_ascii_whitespace().any(|name| name == key));
}

fn transcript(output: &Output) -> String {
    format!(
        "{}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn finished(output: &Output) -> Value {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| line["event"] == "run_finished")
        .unwrap_or_else(|| panic!("missing workflow result:\n{}", transcript(output)))
}

fn outcome<'a>(journal: &'a [Value], node: &str) -> &'a Value {
    let label = format!("Assignment {node}");
    let call = journal
        .iter()
        .find(|row| row["t"] == "call_intent" && row["label"] == label)
        .unwrap_or_else(|| panic!("no dispatch for {label}: {journal:?}"));
    &journal
        .iter()
        .find(|row| row["t"] == "call_finished" && row["key"] == call["key"])
        .unwrap_or_else(|| panic!("no outcome for {label}: {journal:?}"))["outcome"]
}

#[test]
fn edited_diamond_can_finish_in_a_fresh_approved_run() {
    let mut diamond = Diamond::new();
    diamond.failed_run();
    let revision = diamond.edit_b();
    diamond.queue_full_rerun();
    let full = diamond.run(Some(&revision), None);
    assert!(full.status.success(), "{}", transcript(&full));
    let result = &finished(&full)["result"];
    assert_eq!(result["A"], FRESH_A);
    assert_eq!(result["D"], NEW_D);
    // B and C are independent. Either sibling may reach the mock gateway first.
    let siblings = [result["B"].as_str().unwrap(), result["C"].as_str().unwrap()];
    assert!(
        siblings.contains(&NEW_B) && siblings.contains(&FRESH_C),
        "{result}"
    );
    assert_eq!(diamond.dispatches(), (7, 6));
}

#[test]
fn resume_from_node_preserves_upstream_and_reruns_transitive_dependents() {
    let mut diamond = Diamond::new();
    let (prior_run, prior_revision) = diamond.failed_run();
    let prior_journal = diamond.journal(&prior_run);
    let revision = diamond.edit_b();
    assert_ne!(revision, prior_revision);
    diamond.queue_reply(3, NEW_B);
    diamond.queue_reply(4, NEW_D);

    let resumed = diamond.run(Some(&revision), Some(&prior_run));
    assert!(resumed.status.success(), "{}", transcript(&resumed));
    assert_eq!(
        finished(&resumed)["result"],
        json!({"A": PRIOR_A, "B": NEW_B, "C": PRIOR_C, "D": NEW_D})
    );
    assert_eq!(diamond.dispatches(), (5, 4));
    let prompts = diamond.prompts();
    assert!(prompts[2].starts_with("Write the revised first review"));
    assert!(prompts[2].contains(PRIOR_A), "{prompts:?}");
    assert!(prompts[3].starts_with("Combine the reviews"));
    assert!(prompts[3].contains(NEW_B), "{prompts:?}");
    assert!(prompts[3].contains(PRIOR_C), "{prompts:?}");
    let journal = diamond.journal(&prior_run);
    for label in ["A", "C"] {
        assert_eq!(outcome(&journal, label), outcome(&prior_journal, label));
    }
}

#[test]
fn a_second_resume_reuses_both_inherited_and_newly_completed_assignments() {
    let mut diamond = Diamond::new();
    let (first, _) = diamond.failed_run();
    let revision = diamond.edit_b();
    diamond.queue_reply(3, NEW_B);
    diamond.queue_reply(4, NEW_D);
    let second = diamond.run(Some(&revision), Some(&first));
    assert!(second.status.success(), "{}", transcript(&second));
    let result = finished(&second);
    let prior = result["run_id"].as_str().unwrap();
    diamond.queue_reply(5, "second summary");
    let third = diamond.run_from(Some(&revision), Some(("D", prior)));
    assert!(third.status.success(), "{}", transcript(&third));
    assert_eq!(diamond.dispatches(), (6, 5));
    assert_eq!(
        finished(&third)["result"],
        json!({"A": PRIOR_A, "B": NEW_B, "C": PRIOR_C, "D": "second summary"})
    );
}

#[test]
fn resume_refuses_an_inline_output_whose_recorded_digest_no_longer_matches() {
    let mut diamond = Diamond::new();
    let (prior, _) = diamond.failed_run();
    let mut records = diamond.journal(&prior);
    let row = records
        .iter_mut()
        .find(|row| row["outcome"]["value"] == PRIOR_A)
        .unwrap();
    row["outcome"]["value"] = json!("modified after completion");
    let journal = diamond.runs().join(&prior).join("journal.jsonl");
    let mut file = fs::File::create(journal).unwrap();
    for record in records {
        writeln!(file, "{record}").unwrap();
    }
    let revision = diamond.edit_b();
    let refused = diamond.run(Some(&revision), Some(&prior));
    assert!(!refused.status.success(), "{}", transcript(&refused));
    assert_eq!(diamond.dispatches(), (3, 2));
    assert_eq!(fs::read_dir(diamond.runs()).unwrap().count(), 1);
}

#[test]
fn an_interrupted_prior_run_can_supply_its_verified_finished_assignments() {
    let mut diamond = Diamond::new();
    let (prior, _) = diamond.failed_run();
    let mut records = diamond.journal(&prior);
    assert_eq!(records.pop().unwrap()["t"], "run_finished");
    let mut journal = fs::File::create(diamond.runs().join(&prior).join("journal.jsonl")).unwrap();
    for record in records {
        writeln!(journal, "{record}").unwrap();
    }
    let revision = diamond.edit_b();
    diamond.queue_reply(3, NEW_B);
    diamond.queue_reply(4, NEW_D);
    let next = diamond.run(Some(&revision), Some(&prior));
    assert!(next.status.success(), "{}", transcript(&next));
    assert_eq!(diamond.dispatches(), (5, 4));
}

#[test]
fn editing_completed_upstream_node_widens_resume_frontier_or_refuses() {
    let mut diamond = Diamond::new();
    let (prior_run, _) = diamond.failed_run();
    diamond.edit_b();
    diamond.plan["nodes"][0]["prompt"] = json!("Prepare a different source");
    let revision = diamond.save();

    let preview = diamond.run(None, Some(&prior_run));
    assert_eq!(diamond.dispatches(), (3, 2), "{}", transcript(&preview));
    let advertised = transcript(&preview);
    let advertised_lower = advertised.to_ascii_lowercase();
    let names_node = |text: &str, id: &str| {
        text.split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word == id)
    };
    if (advertised_lower.contains("rerun") || advertised_lower.contains("re-run"))
        && ["A", "B", "C", "D"]
            .iter()
            .all(|id| names_node(&advertised, id))
    {
        diamond.queue_full_rerun();
        let approved = diamond.run(Some(&revision), Some(&prior_run));
        assert!(approved.status.success(), "{}", transcript(&approved));
        assert_eq!(diamond.dispatches(), (7, 6));
        assert!(diamond.prompts()[2].starts_with("Prepare a different source"));
    } else {
        let refused = diamond.run(Some(&revision), Some(&prior_run));
        let diagnostic = transcript(&refused);
        assert!(!refused.status.success(), "{diagnostic}");
        assert!(names_node(&diagnostic, "A"), "{diagnostic}");
        assert_eq!(diamond.dispatches(), (3, 2), "{diagnostic}");
    }
}

#[test]
fn resume_rejects_missing_and_stale_plan_approval_without_dispatch() {
    let mut diamond = Diamond::new();
    let (prior_run, prior_revision) = diamond.failed_run();
    diamond.edit_b();

    for revision in [None, Some(prior_revision.as_str())] {
        let rejected = diamond.run(revision, Some(&prior_run));
        let diagnostic = transcript(&rejected);
        assert!(!rejected.status.success(), "{diagnostic}");
        assert_eq!(diamond.dispatches(), (3, 2), "{diagnostic}");
        assert_eq!(fs::read_dir(diamond.runs()).unwrap().count(), 1);
        let expected = if revision.is_some() {
            "changed after approval"
        } else {
            "--plan-revision"
        };
        assert!(diagnostic.contains(expected), "{diagnostic}");
    }
}

#[test]
fn resume_never_reuses_a_completed_output_without_prior_node_digests() {
    let mut diamond = Diamond::new();
    let (prior_run, _) = diamond.failed_run();
    diamond.make_prior_run_legacy(&prior_run);
    let old_result = support::captured(
        diamond.command(&[
            "workflow",
            "result",
            "--json",
            "--agent",
            "Assignment A",
            &prior_run,
        ]),
        LIMIT,
    );
    assert!(old_result.status.success(), "{}", transcript(&old_result));
    let result: Value = serde_json::from_slice(&old_result.stdout).unwrap();
    assert_eq!(result["value"], PRIOR_A);

    let revision = diamond.edit_b();
    diamond.queue_full_rerun();
    let resumed = diamond.run(Some(&revision), Some(&prior_run));
    let diagnostic = transcript(&resumed);
    if resumed.status.success() {
        let result = finished(&resumed);
        assert_eq!(result["result"]["A"], FRESH_A);
        assert_ne!(result["result"]["C"], PRIOR_C);
        assert_eq!(diamond.dispatches(), (7, 6), "{diagnostic}");
        let prompts = diamond.prompts();
        assert!(prompts[2].starts_with("Prepare the source"));
        assert!(
            prompts[2..]
                .iter()
                .all(|prompt| !prompt.contains(PRIOR_A) && !prompt.contains(PRIOR_C)),
            "{diagnostic}"
        );
    } else {
        let lower = diagnostic.to_ascii_lowercase();
        assert!(
            lower.contains("digest") || lower.contains("evidence") || lower.contains("legacy"),
            "{diagnostic}"
        );
        assert_eq!(diamond.dispatches(), (3, 2), "{diagnostic}");
    }
}
