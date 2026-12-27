//! Through the binary: an approved Hyper plan runs, its assignments commit in their worktrees, and
//! their work ends up joined and checked on one branch.
use crate::mock_gateway::{HeadlessScenario, StandaloneGateway};
use crate::support;

use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(60);

struct Hyper {
    gateway: StandaloneGateway,
    home: tempfile::TempDir,
    repo: PathBuf,
    /// How many submissions earlier runs made.
    seen: usize,
    /// Where the program looks for `git`, when that is another one.
    path: Option<std::ffi::OsString>,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let who = [
        "-c",
        "user.name=Agent",
        "-c",
        "user.email=agent@example.invalid",
    ];
    let mut git = Command::new("git");
    git.arg("-C").arg(dir).args(who).args(args);
    let out = git.output().unwrap();
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "git {args:?}: {error}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}
fn commit(dir: &Path, file: &str, text: &str) {
    fs::write(dir.join(file), text).unwrap();
    git(dir, &["add", file]);
    git(dir, &["commit", "-q", "-m", &format!("write {file}")]);
}
fn shown(output: &Output) -> String {
    let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
    format!(
        "{}\n{}{}",
        output.status,
        text(&output.stdout),
        text(&output.stderr)
    )
}

impl Hyper {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let repo = home.path().join("repo");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        commit(&repo, "README.md", "a repository\n");
        let repo = repo.canonicalize().unwrap();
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
        let roster: Value =
            serde_json::from_str(include_str!("../data/runner/roster.json")).unwrap();
        gateway.set_model_options(roster.clone(), roster);
        gateway.hold_turns();
        Self {
            gateway,
            home,
            repo,
            seen: 0,
            path: None,
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = support::talaria(args, self.home.path());
        command.env("TALARIA_CONFIG_DIR", self.home.path().join("config"));
        command
    }

    /// Write a plan of two assignments that start together. Gives its path and its revision.
    fn plan(&self, check: Option<&str>, words: &str) -> (String, String) {
        self.plan_of(&[("lexer", &[]), ("grammar", &[])], check, words)
    }

    /// [`Self::plan`], of these assignments and those they depend on.
    fn plan_of(
        &self,
        nodes: &[(&str, &[&str])],
        check: Option<&str>,
        words: &str,
    ) -> (String, String) {
        let node = |&(id, after): &(&str, &[&str])| {
            json!({"id":id,"title":format!("Write {id}"),"prompt":format!("write {id} {words}"),
                "expected_result":"A commit","model":"scripted-model","provider":"scripted",
                "effort":"medium","toolsets":["terminal"],"depends_on":after})
        };
        let nodes: Vec<Value> = nodes.iter().map(node).collect();
        let mut plan = json!({"name":"parser","description":"Two parts of one parser",
            "nodes":nodes});
        if let Some(check) = check {
            plan["check"] = json!(check);
        }
        let path = self.home.path().join("parser.plan.json");
        fs::write(&path, plan.to_string()).unwrap();
        let revision = talaria_workflow::hivecode_plan::revision(plan.to_string().as_bytes());
        (path.to_str().unwrap().to_owned(), revision)
    }

    fn runs(&self) -> PathBuf {
        self.home.path().join("runs")
    }

    /// Start the plan with `args`. Each of `agents` is the prompt of an agent, the file it commits
    /// and what it writes. Gives the program at work, when all agents are done.
    fn start(&self, args: &[&str], agents: &[(&str, &str, &str)]) -> Child {
        // What ended the turns of an earlier run would end these before their work is committed.
        self.gateway.hold_turns();
        let known = folders(&self.runs());
        let mut command = self.command(&["workflow", "run", "--profile", "fixture"]);
        command.args(args).arg("--runs-dir").arg(self.runs());
        command.arg("--cwd").arg(&self.repo);
        command.envs(self.path.iter().map(|path| ("PATH", path)));
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = command.spawn().unwrap();
        for (done, (prompt, file, text)) in agents.iter().enumerate() {
            commit(&self.folder_of(prompt), file, text);
            self.gateway.end_turn(prompt, Ok("done"));
            // The order in which the assignments finish is that of `agents`.
            let new = folders(&self.runs()).into_iter();
            let run = new.into_iter().find(|run| !known.contains(run)).unwrap();
            let until = Instant::now() + LIMIT;
            let finished = || {
                let journal = fs::read_to_string(run.join("journal.jsonl")).unwrap();
                journal.matches("\"event\":\"agent_finished\"").count()
            };
            while finished() <= done {
                assert!(Instant::now() < until, "{prompt:?} did not finish");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        child
    }

    /// [`Self::start`], to its end. Gives what the program printed and the run's folder.
    fn run(&mut self, args: &[&str], agents: &[(&str, &str, &str)]) -> (Output, PathBuf) {
        let known = folders(&self.runs());
        let output = self.start(args, agents).wait_with_output().unwrap();
        self.seen = self.gateway.requests("prompt.submit").len();
        let mut new = folders(&self.runs()).into_iter();
        let new = new.find(|run| !known.contains(run));
        let run = new.unwrap_or_else(|| panic!("{}", shown(&output)));
        (output, run)
    }

    /// The working folder of the agent that has `prompt`, once it has it.
    fn folder_of(&self, prompt: &str) -> PathBuf {
        let until = Instant::now() + LIMIT;
        loop {
            let submitted = self.gateway.requests("prompt.submit");
            let mut submitted = submitted.iter().skip(self.seen);
            let text = |params: &Value| params["text"].as_str().unwrap_or_default().to_owned();
            if let Some(submit) = submitted.find(|s| text(&s.params).contains(prompt)) {
                let session = submit.params["session_id"].as_str().unwrap();
                let number: usize = session.rsplit('-').next().unwrap().parse().unwrap();
                let create = &self.gateway.requests("session.create")[number - 1];
                return create.params["cwd"].as_str().unwrap().into();
            }
            assert!(Instant::now() < until, "no agent was asked to {prompt:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
fn wait_for(path: &Path) {
    let until = Instant::now() + LIMIT;
    while !path.exists() {
        assert!(Instant::now() < until, "no {}", path.display());
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn folders(runs: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(runs).into_iter().flatten();
    let folders = entries.map(|entry| entry.unwrap().path());
    folders
        .filter(|path| path.join("journal.jsonl").exists())
        .collect()
}

#[test]
fn an_approved_plan_ends_with_its_work_joined_and_checked_on_one_branch() {
    let mut hyper = Hyper::new();
    let check = "test -f lexer.txt && test -f grammar.txt && echo both are here";
    let (plan, revision) = hyper.plan(Some(check), "now");

    // What a person reads before they approve, and what a program reads.
    let read = hyper
        .command(&["workflow", "check", &plan])
        .output()
        .unwrap();
    let words = [
        "After the last assignment, this command runs on the joined work, at the top of the repository, as you, on this computer:",
        &format!("  {check}"),
        "It runs code the agents wrote, and nobody asks again.",
        &format!("Plan revision {revision}\n"),
    ];
    assert!(shown(&read).contains(&words.join("\n")), "{}", shown(&read));
    assert!(!shown(&read).contains("warning ("), "{}", shown(&read));
    let read = hyper
        .command(&["workflow", "check", "--json", &plan])
        .output()
        .unwrap();
    let read: Value = serde_json::from_slice(&read.stdout).unwrap();
    assert_eq!(
        (&read["plan_check"], &read["warnings"]),
        (&json!(check), &json!([]))
    );

    let (output, run) = hyper.run(
        &[&plan, "--plan-revision", &revision],
        &[
            ("write lexer", "lexer.txt", "tokens\n"),
            ("write grammar", "grammar.txt", "rules\n"),
        ],
    );
    let text = shown(&output);
    assert_eq!(output.status.code(), Some(0), "{text}");
    let id = run.file_name().unwrap().to_str().unwrap();
    let branch = format!("talaria/joined/{id}-1");
    let at = git(&hyper.repo, &["rev-parse", &branch]);
    let words = [
        &format!("Joined the work of 2 assignments. The check passed: {check}\n"),
        &format!(
            "Branch {branch} is at {}. Not pushed, not merged. To take it: git merge {branch}\n",
            &at[..12]
        ),
        "Result:\n",
    ];
    assert!(text.contains(&words.concat()), "{text}");
    for said in [
        "joining the work of 2 assignments\n",
        "running the check; what it prints is in ",
    ] {
        assert!(text.contains(said), "{text}");
    }
    // It is one merge away for the person, whose checkout has not changed until then.
    assert_eq!(git(&hyper.repo, &["status", "--porcelain"]), "");
    git(&hyper.repo, &["merge", "-q", &branch]);
    assert_eq!(
        fs::read_to_string(hyper.repo.join("grammar.txt")).unwrap(),
        "rules\n"
    );
}

#[test]
fn the_run_says_when_it_checks_again_without_what_two_added_to_a_program() {
    let mut hyper = Hyper::new();
    fs::write(hyper.repo.join("words.txt"), "").unwrap();
    git(&hyper.repo, &["add", "words.txt"]);
    git(&hyper.repo, &["commit", "-q", "-m", "words"]);
    let (plan, revision) = hyper.plan(Some("test $(wc -l < words.txt) -eq 1"), "now");
    let agents = [
        ("write lexer", "words.txt", "tokens\n"),
        ("write grammar", "words.txt", "rules\n"),
    ];
    let approved = [&plan[..], "--plan-revision", &revision];
    let text = shown(&hyper.run(&approved, &agents).0);
    let first = text.find("\nlog: running the check; what it prints is in ");
    let again = "\nlog: running the check again, without the text of several agents at the same place of a program; what it prints is in ";
    assert!(first.is_some() && first < text.find(again), "{text}");
    assert!(text.contains("The check passed: test "), "{text}");
}

#[test]
fn a_failed_check_and_work_that_does_not_fit_are_in_the_printed_end_and_in_its_json() {
    let mut hyper = Hyper::new();
    let (plan, revision) = hyper.plan(Some("echo no; exit 9"), "now");
    let agents = [
        ("write lexer", "README.md", "tokens\n"),
        ("write grammar", "README.md", "rules\n"),
    ];
    let approved = [&plan[..], "--plan-revision", &revision];
    let (output, run) = hyper.run(&approved, &agents);
    let text = shown(&output);
    assert_eq!(output.status.code(), Some(5), "{text}");
    let joins = run.canonicalize().unwrap().join("joins/1");
    let words = format!(
        "Completed with failures: the check failed on the joined work; the work of 1 assignment could not be joined.\n\
         Joined the work of 1 of 2 assignments. The check failed with exit code 9, so no branch was made: echo no; exit 9\n\
         Log: {0}/check.log\n\
         Joined files: {0}/checkout\n\
         The assignments' own branches are unchanged.\n\
         Not in it: Write grammar: conflicts in README.md (also changed by Write lexer), on branch talaria/wf/",
        joins.display()
    );
    assert!(text.contains(&words), "{text}");

    let (output, _) = hyper.run(&[&["--json"], &approved[..]].concat(), &agents);
    let events = String::from_utf8(output.stdout).unwrap();
    let last = events
        .lines()
        .rfind(|line| line.contains("\"run_finished\""))
        .unwrap();
    let last: Value = serde_json::from_str(last).unwrap();
    assert_eq!(last["joined_work"]["check"]["exit"], 9, "{last}");
    assert_eq!(
        last["joined_work"]["set_aside"][0]["assignment"],
        "Write grammar"
    );
}

/// Run the command that the end of a run names after a failed check, and set some work aside. Gives
/// what it printed.
fn find_failing(hyper: &Hyper, end: &str) -> String {
    let words = "To find the work that makes the check fail and join the rest: talaria ";
    let command = end.lines().find_map(|line| line.strip_prefix(words));
    let command = command.unwrap_or_else(|| panic!("{end}"));
    // A shell reads it as it stands there. Nobody is asked, because there is no terminal.
    let mut shell = Command::new("sh");
    let talaria = hyper.command(&[]);
    shell.envs(
        talaria
            .get_envs()
            .filter_map(|(name, value)| Some((name, value?))),
    );
    shell
        .arg("-c")
        .arg(format!("\"$0\" {command} --yes"))
        .arg(talaria.get_program());
    let output = shell.current_dir(hyper.home.path()).output().unwrap();
    let text = shown(&output);
    assert_eq!(output.status.code(), Some(5), "{text}");
    text
}

#[test]
fn work_that_starts_from_work_that_fails_is_set_aside_with_it_and_says_so() {
    let mut hyper = Hyper::new();
    let nodes: [(&str, &[&str]); 3] = [
        ("lexer", &[]),
        ("grammar", &[]),
        ("docs", &["lexer", "grammar"]),
    ];
    let (plan, revision) = hyper.plan_of(&nodes, Some("! grep -sx bad *.txt"), "now");
    let agents = [
        ("write lexer now", "lexer.txt", "bad\n"),
        ("write grammar now", "grammar.txt", "good\n"),
        ("write docs now", "docs.txt", "good\n"),
    ];
    let (output, run) = hyper.run(&[&plan, "--plan-revision", &revision], &agents);
    let text = shown(&output);
    assert_eq!(output.status.code(), Some(5), "{text}");
    // The docs hold the work of both and are judged first. Talaria's merge for their start is
    // nobody's work.
    let text = find_failing(&hyper, &text);
    let judged = "(1 commit): the check passed without it and failed with it (2 of 2 each)";
    for words in [
        "Joined the work of 1 of 3 agents. The check passed.\n",
        "Commits: 1 landed, 2 set aside, 0 left out, 0 saved.\n",
        &format!("\n  Write docs {judged}; it is built on Write lexer\n"),
        &format!("\n  Write lexer {judged}\n"),
    ] {
        assert!(text.contains(words), "{words}: {text}");
    }
    let id = run.file_name().unwrap().to_str().unwrap();
    let branch = format!("talaria/joined/{id}-1");
    let files = git(&hyper.repo, &["ls-tree", "--name-only", &branch]);
    assert_eq!(files, "README.md\ngrammar.txt");
    assert!(!run.join("joins/2").exists());
}

#[test]
fn the_command_a_failed_check_names_goes_on_with_the_join_and_the_check_of_the_run() {
    let mut hyper = Hyper::new();
    let ran = hyper.home.path().join("ran");
    let check = format!("-x; echo x >> '{}'; ! grep -sx bad *.txt", ran.display());
    let (plan, revision) = hyper.plan(Some(&check), "now");
    let (output, run) = hyper.run(
        &[&plan, "--plan-revision", &revision],
        &[
            ("write lexer", "lexer.txt", "good\n"),
            ("write grammar", "grammar.txt", "bad\n"),
        ],
    );
    let text = shown(&output);
    assert_eq!(output.status.code(), Some(5), "{text}");
    let ran = || fs::read_to_string(&ran).unwrap().lines().count();
    assert_eq!(ran(), 1, "a run checks once: {text}");
    let join = run.join("joins/1/join.jsonl");
    let before = fs::read_to_string(&join).unwrap();
    let text = find_failing(&hyper, &text);
    let id = run.file_name().unwrap().to_str().unwrap();
    assert!(
        text.contains("Joined the work of 1 of 2 agents. The check passed.\n"),
        "{text}"
    );
    let words = "  Write grammar (1 commit): the check passed without it and failed with it (2 of 2 each), after 1 other\n";
    assert!(text.contains(words), "{text}");
    let branch = format!("talaria/joined/{id}-1");
    let files = git(&hyper.repo, &["ls-tree", "--name-only", &branch]);
    assert_eq!(files, "README.md\nlexer.txt");
    // The whole, which had failed, the start and the first piece, and both answers once more. The
    // first piece alone is what is left, so nothing runs behind them.
    assert_eq!(ran(), 5, "{text}");
    assert!(fs::read_to_string(&join).unwrap().starts_with(&before));
    assert!(!run.join("joins/2").exists());
}

#[test]
fn work_that_an_older_run_made_is_named_when_only_its_answer_was_taken_over() {
    let mut hyper = Hyper::new();
    let (plan, revision) = hyper.plan(Some("test -f lexer.txt"), "now");
    let agents = [
        ("write lexer now", "lexer.txt", "tokens\n"),
        ("write grammar now", "grammar.txt", "rules\n"),
    ];
    let (output, first) = hyper.run(&[&plan, "--plan-revision", &revision], &agents);
    assert_eq!(output.status.code(), Some(0), "{}", shown(&output));
    let first = first.file_name().unwrap().to_str().unwrap().to_owned();

    // The grammar runs again. The lexer's answer is reused, and its commit is not in the new run.
    let (_, revision) = hyper.plan(Some("test ! -f lexer.txt"), "now");
    let from = ["--from-node", "grammar", "--prior-run", &first];
    let again = [&[&plan[..], "--plan-revision", &revision], &from[..]].concat();
    let (output, second) = hyper.run(&again, &agents[1..]);
    let text = shown(&output);
    assert_eq!(output.status.code(), Some(0), "{text}");
    let words =
        format!("Not in it: Write lexer: kept from run {first}, on branch talaria/wf/{first}/");
    assert!(
        text.contains("Joined the work of 1 assignment. The check passed"),
        "{text}"
    );
    assert!(text.contains(&words), "{text}");

    // A run that takes both over names the run that made the work, and not the one between.
    let second = second.file_name().unwrap().to_str().unwrap().to_owned();
    let from_second = ["--from-node", "grammar", "--prior-run", &second];
    let again = [&[&plan[..], "--plan-revision", &revision], &from_second[..]].concat();
    let (output, _) = hyper.run(&again, &agents[1..]);
    assert!(shown(&output).contains(&words), "{}", shown(&output));

    // Once the person has merged it, the new run starts from it, and nothing is missing.
    git(
        &hyper.repo,
        &["merge", "-q", &format!("talaria/joined/{first}-1~1")],
    );
    let (_, revision) = hyper.plan(None, "now");
    let again = [&[&plan[..], "--plan-revision", &revision], &from[..]].concat();
    let (output, _) = hyper.run(&again, &[("write grammar now", "more.txt", "more rules\n")]);
    let text = shown(&output);
    assert_eq!(output.status.code(), Some(0), "{text}");
    assert!(!text.contains("Joined the work"), "{text}");
}

#[test]
fn an_assignment_starts_from_the_work_it_depends_on_and_everyone_is_told() {
    let mut hyper = Hyper::new();
    let nodes: [(&str, &[&str]); 3] = [
        ("lexer", &[]),
        ("grammar", &[]),
        ("docs", &["lexer", "grammar"]),
    ];
    let check = "test -f lexer.txt && test -f grammar.txt && test -f docs.txt";
    let (plan, revision) = hyper.plan_of(&nodes, Some(check), "now");
    let read = hyper
        .command(&["workflow", "check", &plan])
        .output()
        .unwrap();
    let words = "An assignment starts from the committed work of those it depends on.\n\
                 After the last assignment, this command runs";
    assert!(shown(&read).contains(words), "{}", shown(&read));

    let agents = [
        ("write lexer now", "lexer.txt", "tokens\n"),
        ("write grammar now", "grammar.txt", "rules\n"),
        ("write docs now", "docs.txt", "words\n"),
    ];
    let (output, run) = hyper.run(&[&plan, "--plan-revision", &revision], &agents);
    let text = shown(&output);
    assert_eq!(output.status.code(), Some(0), "{text}");
    let words =
        "The folder starts from the committed work of \"Write lexer\" and \"Write grammar\".";
    for said in [
        format!("agent Write docs: {words}\n"),
        format!("Joined the work of 3 assignments. The check passed: {check}\n"),
    ] {
        assert!(text.contains(&said), "{text}");
    }
    let told = |hyper: &Hyper| {
        let submitted = hyper.gateway.requests("prompt.submit");
        let text = submitted.last().unwrap().params["text"].clone();
        text.as_str().unwrap().to_owned()
    };
    assert!(told(&hyper).contains(words), "{}", told(&hyper));
    let first = run.file_name().unwrap().to_str().unwrap().to_owned();
    let read = hyper
        .command(&["workflow", "join", &first, "--runs-dir"])
        .arg(hyper.runs())
        .output()
        .unwrap();
    let text = shown(&read);
    assert!(
        text.contains(&format!("agent Write docs: {words}")),
        "{text}"
    );
    assert!(text.contains("3 commits from 3 agents to join"), "{text}");

    // The docs alone run again. Their agent is told where the work is that they do not start from.
    let from = ["--from-node", "docs", "--prior-run", &first];
    let again = [&[&plan[..], "--plan-revision", &revision], &from[..]].concat();
    let (output, _) = hyper.run(&again, &agents[2..]);
    for title in ["Write lexer", "Write grammar"] {
        let words = format!(
            "The folder's history does not have commits of \"{title}\": kept from run {first}, on branch talaria/wf/{first}/"
        );
        assert!(told(&hyper).contains(&words), "{}", told(&hyper));
    }
    let text = shown(&output);
    assert!(
        text.contains("Not in it: Write lexer: kept from run"),
        "{text}"
    );
}

#[test]
fn a_resume_ends_the_check_of_a_runner_that_was_killed() {
    let hyper = Hyper::new();
    let (ran, go) = (hyper.home.path().join("ran"), hyper.home.path().join("go"));
    let check = format!(
        "echo x >> {0}; while [ ! -e {1} ]; do sleep 0.05; done; echo y >> {0}",
        ran.display(),
        go.display()
    );
    let (plan, revision) = hyper.plan(Some(&check), "now");
    let agents = [
        ("write lexer", "lexer.txt", "tokens\n"),
        ("write grammar", "grammar.txt", "rules\n"),
    ];
    let mut runner = hyper.start(&[&plan, "--plan-revision", &revision], &agents);
    wait_for(&ran);
    let run = folders(&hyper.runs()).remove(0);
    let id = run.file_name().unwrap().to_str().unwrap();
    // The system ends the runner at once. The check goes on, and nothing would ever end it.
    runner.kill().unwrap();
    runner.wait().unwrap();

    let mut resume = hyper.command(&["workflow", "resume", id, "--runs-dir"]);
    resume
        .arg(hyper.runs())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let resume = resume.spawn().unwrap();
    let until = Instant::now() + LIMIT;
    let runs = || fs::read_to_string(&ran).unwrap();
    while runs() != "x\nx\n" {
        assert!(Instant::now() < until, "the check did not run again");
        std::thread::sleep(Duration::from_millis(20));
    }
    fs::write(&go, "").unwrap();
    let output = resume.wait_with_output().unwrap();
    let text = shown(&output);
    assert_eq!(output.status.code(), Some(0), "{text}");
    // The first one never came to its end.
    assert_eq!(runs(), "x\nx\ny\n", "{text}");
    let branch = format!("talaria/joined/{id}-1");
    assert_eq!(
        git(&hyper.repo, &["show", &format!("{branch}:grammar.txt")]),
        "rules"
    );
    assert_eq!(
        hyper.gateway.requests("prompt.submit").len(),
        2,
        "no agent runs again"
    );
}

/// A folder with a `git` that runs `before` ahead of the real one.
#[cfg(unix)]
pub(crate) fn other_git(home: &Path, before: &str) -> std::ffi::OsString {
    use std::os::unix::fs::PermissionsExt;
    let real = Command::new("sh").args(["-c", "command -v git"]).output();
    let real = String::from_utf8(real.unwrap().stdout).unwrap();
    let bin = home.join("bin");
    fs::create_dir(&bin).unwrap();
    let git = bin.join("git");
    let script = format!("#!/bin/sh\n{before}\nexec {} \"$@\"\n", real.trim());
    fs::write(&git, script).unwrap();
    fs::set_permissions(&git, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var_os("PATH").unwrap();
    std::env::join_paths([bin].into_iter().chain(std::env::split_paths(&path))).unwrap()
}

#[cfg(unix)]
#[test]
fn an_assignment_waits_for_all_the_work_it_starts_from_when_git_breaks() {
    // As many of these Git commands fail as the file has characters.
    let cases = [("merge", "x", true), ("merge", "xx", false)];
    for (what, faults, starts) in cases.into_iter().chain([("--no-walk", "x", true)]) {
        let mut hyper = Hyper::new();
        let fault = hyper.home.path().join("fault");
        let before = format!(
            "case \" $* \" in *\" {what} \"*) if [ -s {0} ]; then truncate -s -1 {0}; echo 'fatal: no space left' >&2; exit 128; fi;; esac",
            fault.display()
        );
        let path = other_git(hyper.home.path(), &before);
        fs::write(&fault, faults).unwrap();
        let nodes: [(&str, &[&str]); 4] = [
            ("lexer", &[]),
            ("grammar", &[]),
            ("types", &[]),
            ("docs", &["lexer", "grammar", "types"]),
        ];
        let (plan, revision) = hyper.plan_of(&nodes, None, "now");
        let agents = ["lexer", "grammar", "types"].map(|id| (format!("write {id} now"), id));
        let agents = agents
            .each_ref()
            .map(|(prompt, id)| (&prompt[..], *id, "x\n"));
        hyper.path = Some(path);
        let runner = hyper.start(&[&plan, "--plan-revision", &revision], &agents);
        let all = "The folder starts from the committed work of \"Write lexer\", \"Write grammar\" and \"Write types\".";
        let told = |hyper: &Hyper| {
            hyper.folder_of("write docs now");
            let submitted = hyper.gateway.requests("prompt.submit");
            let text = submitted.last().unwrap().params["text"].clone();
            hyper.gateway.end_turn("write docs now", Ok("done"));
            text.as_str().unwrap().to_owned()
        };
        if starts {
            let told = told(&hyper);
            assert!(told.contains(all), "{told}");
        }
        let output = runner.wait_with_output().unwrap();
        let text = shown(&output);
        let code = i32::from(!starts);
        assert_eq!(output.status.code(), Some(code), "{text}");
        assert_eq!(fs::read_to_string(&fault).unwrap(), "");
        if starts {
            continue;
        }
        let why = "Write docs: the work it starts from could not be put together: Write ";
        assert!(text.contains(why), "{text}");
        assert!(text.contains(": no space left\n"), "{text}");
        assert_eq!(hyper.gateway.requests("prompt.submit").len(), 3, "{text}");
        // Nothing was decided for good.
        let run = folders(&hyper.runs()).remove(0);
        let id = run.file_name().unwrap().to_str().unwrap();
        let mut resume = hyper.command(&["workflow", "resume", id, "--runs-dir"]);
        resume
            .arg(hyper.runs())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let resume = resume.spawn().unwrap();
        let told = told(&hyper);
        assert!(told.contains(all), "{told}");
        let output = resume.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{}", shown(&output));
    }
}

/// The lines that an agent with this prompt was told of its start, by the last run.
fn told_of_start(hyper: &Hyper, prompt: &str) -> Vec<String> {
    let submitted = hyper.gateway.requests("prompt.submit");
    let mut submitted = submitted.iter().rev();
    let text = |params: &Value| params["text"].as_str().unwrap().to_owned();
    let last = submitted.find(|sent| text(&sent.params).contains(prompt));
    let text = text(&last.unwrap().params);
    let lines = text.lines().filter(|line| line.starts_with("The folder"));
    lines.map(str::to_owned).collect()
}

#[test]
fn work_that_an_older_run_made_is_missing_until_an_agent_takes_it_in() {
    let mut hyper = Hyper::new();
    let nodes: [(&str, &[&str]); 3] = [
        ("lexer", &[]),
        ("grammar", &["lexer"]),
        ("docs", &["grammar"]),
    ];
    let (plan, revision) = hyper.plan_of(&nodes, None, "now");
    let agents = [
        ("write lexer now", "lexer.txt", "tokens\n"),
        ("write grammar now", "grammar.txt", "rules\n"),
        ("write docs now", "docs.txt", "words\n"),
    ];
    let (_, first) = hyper.run(&[&plan, "--plan-revision", &revision], &agents);
    let first = first.file_name().unwrap().to_str().unwrap().to_owned();
    let from = ["--from-node", "grammar", "--prior-run", &first];
    let again = [&[&plan[..], "--plan-revision", &revision], &from[..]].concat();
    let missing = format!(
        "The folder's history does not have commits of \"Write lexer\": kept from run {first}, on branch talaria/wf/{first}/"
    );
    let there = "The folder starts from the committed work of \"Write grammar\".";

    // Nobody takes it in, so it is missing in both.
    let (output, _) = hyper.run(&again, &agents[1..]);
    let [grammar] = &told_of_start(&hyper, "write grammar now")[..] else {
        panic!("{}", shown(&output));
    };
    assert!(grammar.starts_with(&missing), "{grammar}");
    assert_eq!(
        told_of_start(&hyper, "write docs now"),
        [there, &grammar[..]]
    );
    let text = shown(&output);
    for title in ["Write grammar", "Write docs"] {
        let note =
            format!("The start of {title} does not have commits of Write lexer: kept from run");
        assert!(text.contains(&note), "{text}");
    }

    // The agent of the grammar does what its message says.
    hyper.gateway.hold_turns();
    let mut command = hyper.command(&["workflow", "run", "--profile", "fixture"]);
    command.args(&again).arg("--runs-dir").arg(hyper.runs());
    command.arg("--cwd").arg(&hyper.repo);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = command.spawn().unwrap();
    let tree = hyper.folder_of("write grammar now");
    let branch = grammar.trim_end_matches('.').rsplit(' ').next().unwrap();
    git(&tree, &["merge", "-q", "--no-edit", branch]);
    commit(&tree, "grammar.txt", "rules 2\n");
    hyper.gateway.end_turn("write grammar now", Ok("done"));
    let tree = hyper.folder_of("write docs now");
    assert!(tree.join("lexer.txt").exists());
    assert_eq!(told_of_start(&hyper, "write docs now"), [there]);
    hyper.gateway.end_turn("write docs now", Ok("done"));
    child.wait_with_output().unwrap();
}

#[test]
fn work_that_an_older_run_made_is_looked_for_in_the_checkout_of_the_new_run() {
    // A squash merge leaves the commit of the older run out of the history.
    for (merged_in_new, squashed) in [(true, false), (false, false), (true, true)] {
        let mut hyper = Hyper::new();
        let nodes: [(&str, &[&str]); 2] = [("lexer", &[]), ("docs", &["lexer"])];
        let (plan, revision) = hyper.plan_of(&nodes, Some("true"), "now");
        let agents = [
            ("write lexer now", "lexer.txt", "tokens\n"),
            ("write docs now", "docs.txt", "words\n"),
        ];
        let (_, first) = hyper.run(&[&plan, "--plan-revision", &revision], &agents);
        let first = first.file_name().unwrap().to_str().unwrap().to_owned();
        let search = ["log", "--all", "--format=%H", "--grep", "^write lexer.txt$"];
        let lexer = git(&hyper.repo, &search);
        let second = hyper.home.path().join("second");
        let path = second.to_str().unwrap();
        git(
            &hyper.repo,
            &["worktree", "add", "-q", "-b", "second", path],
        );
        let merged_in = if merged_in_new { &second } else { &hyper.repo };
        if squashed {
            git(merged_in, &["merge", "-q", "--squash", &lexer]);
            git(merged_in, &["commit", "-q", "-m", "the lexer (#1)"]);
        } else {
            git(merged_in, &["merge", "-q", "--no-edit", &lexer]);
        }
        hyper.repo = second.canonicalize().unwrap();
        let from = ["--from-node", "docs", "--prior-run", &first];
        let again = [&[&plan[..], "--plan-revision", &revision], &from[..]].concat();
        let (output, _) = hyper.run(&again, &agents[1..]);
        let told = told_of_start(&hyper, "write docs now").join("\n");
        let words = "does not have commits of \"Write lexer\": kept from run";
        assert_eq!(told.contains(words), !merged_in_new, "{told}");
        let text = shown(&output);
        let words = "Not in it: Write lexer: kept from run";
        assert_eq!(text.contains(words), !merged_in_new, "{text}");
    }
}

#[test]
fn work_of_an_older_run_that_talaria_cannot_look_for_is_named() {
    for gone in [false, true] {
        let mut hyper = Hyper::new();
        // The person's own merge program keeps what is there, so a merge changes no file.
        let settings = "[merge \"ours\"]\n\tdriver = true\n";
        fs::write(hyper.home.path().join(".gitconfig"), settings).unwrap();
        commit(&hyper.repo, ".gitattributes", "CHANGES merge=ours\n");
        let nodes: [(&str, &[&str]); 2] = [("lexer", &[]), ("docs", &["lexer"])];
        let (plan, revision) = hyper.plan_of(&nodes, None, "now");
        let agents = [
            ("write lexer now", "CHANGES", "a lexer\n"),
            ("write docs now", "docs.txt", "words\n"),
        ];
        let (_, first) = hyper.run(&[&plan, "--plan-revision", &revision], &agents);
        let first = first.file_name().unwrap().to_str().unwrap().to_owned();
        commit(&hyper.repo, "CHANGES", "of the person\n");
        if gone {
            let trees = hyper.runs().join(&first).join("worktrees");
            let trees = fs::read_dir(trees).unwrap();
            let trees = trees.map(|entry| entry.unwrap().path());
            for tree in trees.filter(|path| path.is_dir()) {
                let path = tree.to_str().unwrap();
                git(&hyper.repo, &["worktree", "remove", "--force", path]);
                let name = tree.file_name().unwrap().to_str().unwrap();
                let branch = format!("talaria/wf/{first}/{name}");
                git(&hyper.repo, &["branch", "-q", "-D", &branch]);
            }
        }
        let from = ["--from-node", "docs", "--prior-run", &first];
        let again = [&[&plan[..], "--plan-revision", &revision], &from[..]].concat();
        let (output, _) = hyper.run(&again, &agents[1..]);
        let told = told_of_start(&hyper, "write docs now").join("\n");
        let (lacks, end) = match gone {
            true => ("may lack work of", "May not be in it"),
            false => ("does not have commits of", "Not in it"),
        };
        let words = format!("{lacks} \"Write lexer\": kept from run {first}");
        assert!(told.contains(&words), "{told}");
        let text = shown(&output);
        let words = format!("{end}: Write lexer: kept from run {first}");
        assert!(text.contains(&words), "{text}");
    }
}
