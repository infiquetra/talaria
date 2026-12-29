//! `talaria workflow post-review`, run as a process on run folders made by hand, with a stand-in
//! for `gh` that keeps everything it gets.
#![cfg(unix)]

use crate::workflow_join_cli::{RUN, Run, commit, err, git, out};
use portable_pty::{PtySize, native_pty_system};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read as _, Write as _},
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

const PR: &str = "https://github.com/acme/app/pull/12";
const REVIEW: &str = "https://github.com/acme/app/pull/12#pullrequestreview-7";

/// A finished review of the branch `feature` and a pull request for it.
struct Place {
    run: Run,
    gh: PathBuf,
    head: String,
}

fn finding(id: &str, file: &str, line: Option<u32>, title: &str, detail: &str) -> Value {
    json!({"id": id, "lens": "correctness", "file": file, "line": line, "severity": "high",
        "title": title, "detail": detail, "suggestion": "Check the length first.",
        "verdict": "confirmed", "reason": "seen", "evidence": []})
}

impl Place {
    fn new() -> Self {
        let mut run = Run::new();
        git(&run.repo, &["switch", "-q", "-c", "feature"]);
        fs::create_dir(run.repo.join("src")).unwrap();
        let head = commit(&run.repo, "src/parse.rs", "one\ntwo\nthree\n");
        run.end("completed");
        let gh = run.temp.path().canonicalize().unwrap().join("gh");
        fs::create_dir(&gh).unwrap();
        // Each kind of call has files with its answer; a call that changes something keeps what
        // it got.
        let script = r#"#!/bin/sh
cd "$(dirname "$0")" || exit 9
{ for word in "$@"; do printf '%s ' "$word"; done; echo; } >> calls
case "$1 $2" in
  "auth status") name=auth ;;
  "repo view") name=repo ;;
  "pr list") name=list; [ "$4" = feature ] || name=other ;;
  "pr view") name=view ;;
  "api user") name=user ;;
  api*/reviews\?*) name=reviews ;;
  api*/files\?*) name=files ;;
  api*/reviews) name=post
    cp ../runs/*/posted-review.json note-at-post.json 2>/dev/null
    cat > part && mv part "posted-$(ls | grep -c '^posted-').json" ;;
  *) echo "stand-in: $*" >&2; exit 97 ;;
esac
[ -f "$name.err" ] && cat "$name.err" >&2
[ -f "$name.hang" ] && sleep 600
[ -f "$name.out" ] && cat "$name.out"
[ -f "$name.code" ] && exit "$(cat "$name.code")"
exit 0
"#;
        let program = gh.join("gh");
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let place = Self { run, gh, head };
        place.says("repo", "acme/app\n");
        place.says("user", "octo\n");
        place.says("other", "[]");
        place.says("reviews", "[]");
        place.says("post", &json!({"id": 7, "html_url": REVIEW}).to_string());
        let patch = "@@ -0,0 +1,3 @@\n+one\n+two\n+three";
        let files = json!([{"filename": "src/parse.rs", "status": "added", "patch": patch}]);
        place.says("files", &files.to_string());
        place.pull_request(&[]);
        place.result(json!({}));
        place
    }

    fn says(&self, call: &str, text: &str) {
        fs::write(self.gh.join(format!("{call}.out")), text).unwrap();
    }

    fn fails(&self, call: &str, code: &str, text: &str) {
        fs::write(self.gh.join(format!("{call}.err")), text).unwrap();
        fs::write(self.gh.join(format!("{call}.code")), code).unwrap();
        self.says(call, "");
    }

    fn row(&self, changes: &[(&str, Value)]) -> Value {
        let mut row = json!({"number": 12, "title": "Add a parser", "url": PR, "state": "OPEN",
            "headRefOid": self.head, "headRefName": "feature", "isCrossRepository": false});
        for (key, value) in changes {
            row[*key] = value.clone();
        }
        row
    }

    fn pull_request(&self, changes: &[(&str, Value)]) {
        let row = self.row(changes);
        self.says("list", &json!([row]).to_string());
        self.says("view", &row.to_string());
    }

    fn result(&self, changes: Value) {
        let mut result = json!({"status": "reviewed", "head_commit": self.head,
            "confirmed": [
                finding("correctness-1", "src/parse.rs", Some(2), "Reads past the end", "The index is not checked."),
                finding("correctness-2", "src/other.rs", Some(9), "Never called", "Nothing calls it.")],
            "uncertain": [], "refuted": [], "not_verified": [],
            "summary": "Two problems in the parser.", "ranked": ["correctness-1", "correctness-2"]});
        for (key, value) in changes.as_object().unwrap() {
            result[key] = value.clone();
        }
        self.outcome(&json!({"v": 1, "outcome": "completed", "result": result,
            "finished_at_ms": 1, "summary": {}}));
    }

    fn outcome(&self, outcome: &Value) {
        fs::write(self.run.dir.join("outcome.json"), outcome.to_string()).unwrap();
    }

    fn command(&self, extra: &[&str]) -> Command {
        let root = self.run.temp.path().canonicalize().unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_talaria"));
        command
            .args(["workflow", "post-review", RUN, "--runs-dir"])
            .arg(self.run.dir.parent().unwrap())
            .args(extra)
            .current_dir(&root)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", root.join("home"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            // Another repository than the one of the run.
            .env("GH_REPO", "stranger/else")
            .env("TALARIA_GH_BIN", self.gh.join("gh"));
        if let Some(profile) = crate::support::coverage_profile() {
            command.env("LLVM_PROFILE_FILE", profile);
        }
        command
    }

    /// Run it where nobody can answer.
    fn alone(&self, extra: &[&str]) -> Output {
        let mut command = self.command(extra);
        command.stdin(Stdio::null()).output().unwrap()
    }

    /// Run it in a terminal and type `answer` when the question is there.
    fn answers(&self, extra: &[&str], answer: &str) -> (i32, String) {
        let terminal = Terminal::open(self.command(extra));
        assert!(
            terminal.shows("Type yes to post it: "),
            "{}",
            terminal.text()
        );
        terminal.types(answer)
    }

    /// Run it in a terminal until it ends without a question.
    fn ends(&self, extra: &[&str]) -> (i32, String) {
        let (code, text) = Terminal::open(self.command(extra)).types("");
        assert!(!text.contains("Type yes"), "it asked: {text}");
        (code, text)
    }

    /// What was sent, in order.
    fn posted(&self) -> Vec<Value> {
        (0..)
            .map_while(|at| fs::read(self.gh.join(format!("posted-{at}.json"))).ok())
            .map(|bytes| serde_json::from_slice(&bytes).unwrap())
            .collect()
    }

    fn calls(&self) -> String {
        fs::read_to_string(self.gh.join("calls")).unwrap_or_default()
    }

    fn note(&self) -> Value {
        let bytes = fs::read(self.run.dir.join("posted-review.json")).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }
}

/// A command in a terminal, as a person sees it.
struct Terminal {
    seen: Arc<Mutex<Vec<u8>>>,
    keys: Box<dyn std::io::Write + Send>,
    child: std::process::Child,
    _pair: portable_pty::PtyPair,
}
impl Terminal {
    fn open(mut command: Command) -> Self {
        let size = PtySize {
            rows: 40,
            cols: 200,
            ..PtySize::default()
        };
        let pair = native_pty_system().openpty(size).expect("pty");
        let name = pair.master.tty_name().expect("its name");
        let end = || {
            let mut file = fs::OpenOptions::new();
            Stdio::from(file.read(true).write(true).open(&name).expect("terminal"))
        };
        let child = command.stdin(end()).stdout(end()).stderr(end()).spawn();
        let mut reader = pair.master.try_clone_reader().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let shared = seen.clone();
        thread::spawn(move || {
            let mut bytes = [0; 4096];
            while let Ok(read @ 1..) = reader.read(&mut bytes) {
                shared.lock().unwrap().extend_from_slice(&bytes[..read]);
            }
        });
        Self {
            seen,
            keys: pair.master.take_writer().unwrap(),
            child: child.unwrap(),
            _pair: pair,
        }
    }
    fn text(&self) -> String {
        let text = String::from_utf8_lossy(&self.seen.lock().unwrap()).into_owned();
        text.replace("\r\n", "\n")
    }
    fn shows(&self, part: &str) -> bool {
        let until = Instant::now() + Duration::from_secs(60);
        while !self.text().contains(part) {
            if Instant::now() > until {
                return false;
            }
            thread::sleep(Duration::from_millis(20));
        }
        true
    }
    fn types(mut self, answer: &str) -> (i32, String) {
        self.keys.write_all(answer.as_bytes()).unwrap();
        self.keys.flush().unwrap();
        let until = Instant::now() + Duration::from_secs(60);
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < until, "it did not end: {}", self.text());
            thread::sleep(Duration::from_millis(20));
        };
        // The end of the text can come after the end of the program.
        let mut text = self.text();
        loop {
            thread::sleep(Duration::from_millis(100));
            let now = self.text();
            if now == text && !now.is_empty() {
                break;
            }
            assert!(Instant::now() < until, "it said nothing");
            text = now;
        }
        (status.code().unwrap_or(-1), text)
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn the_text_is_shown_first_and_is_sent_after_a_typed_yes() {
    let place = Place::new();
    let (code, text) = place.answers(&[], "yes\n");
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("#12 Add a parser"), "{text}");
    assert!(text.contains(PR), "{text}");
    assert!(text.contains("Posted as:         octo"), "{text}");
    assert!(text.contains("Comments at lines: 1"), "{text}");
    assert!(text.contains(REVIEW), "{text}");
    let posted = place.posted();
    let [review] = posted.as_slice() else {
        panic!("{posted:?}")
    };
    assert_eq!(review["event"], "COMMENT");
    assert_eq!(review["commit_id"], place.head);
    let body = review["body"].as_str().unwrap();
    let [comment] = review["comments"].as_array().unwrap().as_slice() else {
        panic!("{review}")
    };
    assert_eq!(comment["path"], "src/parse.rs");
    assert_eq!(
        (&comment["line"], &comment["side"]),
        (&json!(2), &json!("RIGHT"))
    );
    let comment = comment["body"].as_str().unwrap();
    // The text that was shown is the text that was sent.
    for sent in [body, comment] {
        assert!(text.contains(sent), "{sent}\nis not in\n{text}");
        assert!(sent.contains(RUN) && sent.contains("AI model"), "{sent}");
    }
    assert!(comment.contains("Reads past the end"), "{comment}");
    assert!(body.contains("src/other.rs:9") && body.contains("Never called"));
    assert!(body.contains("Two problems in the parser."), "{body}");
    // The note that it goes was on the disk before it went.
    let before = fs::read_to_string(place.gh.join("note-at-post.json")).unwrap();
    assert!(before.contains("sending"), "{before}");
    assert_eq!(place.note()["posts"][0]["state"], "posted");
    // Only one call changes something.
    let changing = |line: &&str| line.contains("POST") || line.contains("--input");
    assert_eq!(place.calls().lines().filter(changing).count(), 1);
}

#[test]
fn every_other_answer_posts_nothing() {
    let place = Place::new();
    for answer in ["y\n", "no\n", "\n", "yes please\n", "\u{4}"] {
        let (code, text) = place.answers(&[], answer);
        assert_eq!(code, 2, "{answer:?}: {text}");
        assert!(text.contains("Nothing was posted."), "{text}");
        assert_eq!(place.posted(), Vec::<Value>::new(), "{answer:?}");
    }
    let output = place.alone(&[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(out(&output).contains("Reads past the end"));
    assert!(
        err(&output).contains("run it in a terminal"),
        "{}",
        err(&output)
    );
    assert_eq!(place.posted(), Vec::<Value>::new());
    assert!(!place.run.dir.join("posted-review.json").exists());
}

#[test]
fn a_yes_typed_before_the_question_is_no_answer() {
    let place = Place::new();
    // The account comes late, so the answer is there long before the question.
    fs::write(place.gh.join("auth.err"), "").unwrap();
    let mut terminal = Terminal::open(place.command(&[]));
    terminal.keys.write_all(b"yes\n").unwrap();
    terminal.keys.flush().unwrap();
    assert!(
        terminal.shows("Type yes to post it: "),
        "{}",
        terminal.text()
    );
    let (code, text) = terminal.types("no\n");
    assert_eq!(code, 2, "{text}");
    assert_eq!(place.posted(), Vec::<Value>::new());
}

#[test]
fn a_run_is_posted_once() {
    let place = Place::new();
    assert_eq!(place.answers(&[], "yes\n").0, 0);
    let (code, text) = place.ends(&[]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("already") && text.contains(REVIEW), "{text}");
    // Without its note, for example from another computer, it finds the review at GitHub. The
    // list can come in several pages.
    fs::remove_file(place.run.dir.join("posted-review.json")).unwrap();
    let body = place.posted()[0]["body"].clone();
    let review = json!([{"user": {"login": "octo"}, "commit_id": place.head, "body": body,
        "html_url": REVIEW}]);
    place.says(
        "reviews",
        &format!("[{{\"user\": null, \"body\": \"\"}}]{review}"),
    );
    let (code, text) = place.ends(&[]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("already") && text.contains(REVIEW), "{text}");
    assert_eq!(place.note()["posts"][0]["state"], "posted");
    // The words of a stranger do not count.
    fs::remove_file(place.run.dir.join("posted-review.json")).unwrap();
    let other = review.to_string().replace("octo", "stranger");
    place.says("reviews", &other);
    assert_eq!(place.answers(&[], "no\n").0, 2);
    assert_eq!(place.posted().len(), 1);
}

#[test]
fn a_lost_answer_is_not_sent_again() {
    let place = Place::new();
    place.fails("post", "1", "error connecting to api.github.com\n");
    let (code, text) = place.answers(&[], "yes\n");
    assert_eq!(code, 1, "{text}");
    assert!(
        text.contains("does not know whether the review was posted"),
        "{text}"
    );
    assert!(text.contains(PR) && text.contains("octo"), "{text}");
    assert_eq!(place.posted().len(), 1);
    // Not there: still nothing goes, also when the pull request has moved on.
    let (code, text) = place.ends(&[]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("does not send it again"), "{text}");
    let review = json!([{"user": {"login": "octo"}, "commit_id": place.head,
        "body": place.posted()[0]["body"], "html_url": REVIEW}]);
    place.says("reviews", &review.to_string());
    place.pull_request(&[("headRefOid", json!("c".repeat(40)))]);
    let (code, text) = place.ends(&[]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("already") && text.contains(REVIEW), "{text}");
    assert_eq!(place.posted().len(), 1);
}

#[test]
fn a_kill_while_it_is_sent_counts_as_sent() {
    let place = Place::new();
    fs::write(place.gh.join("post.hang"), "").unwrap();
    let mut terminal = Terminal::open(place.command(&[]));
    assert!(terminal.shows("Type yes to post it: "));
    terminal.keys.write_all(b"yes\n").unwrap();
    terminal.keys.flush().unwrap();
    let until = Instant::now() + Duration::from_secs(60);
    while place.posted().is_empty() {
        assert!(Instant::now() < until, "{}", terminal.text());
        thread::sleep(Duration::from_millis(20));
    }
    drop(terminal);
    let (code, text) = place.ends(&[]);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("does not send it again"), "{text}");
    assert_eq!(place.posted().len(), 1);
}

#[test]
fn a_no_of_github_leaves_the_run_unposted() {
    let place = Place::new();
    place.fails("post", "1", "gh: Validation Failed (HTTP 422)\n");
    let (code, text) = place.answers(&[], "yes\n");
    assert_eq!(code, 1, "{text}");
    assert!(
        text.contains("HTTP 422") && text.contains("Nothing was posted"),
        "{text}"
    );
    for file in ["post.err", "post.code"] {
        fs::remove_file(place.gh.join(file)).unwrap();
    }
    place.says("post", &json!({"html_url": REVIEW}).to_string());
    assert_eq!(place.answers(&[], "yes\n").0, 0);
    assert_eq!(place.posted().len(), 2);
}

#[test]
fn a_change_while_the_question_waits_stops_it() {
    let place = Place::new();
    type Change = fn(&Place);
    let changes: [(Change, &str); 4] = [
        (
            |place| {
                let row = place.row(&[("headRefOid", json!("c".repeat(40)))]);
                place.says("view", &row.to_string());
            },
            "newest commit",
        ),
        (
            |place| {
                let row = place.row(&[("state", json!("MERGED"))]);
                place.says("view", &row.to_string());
            },
            "is merged",
        ),
        (|place| place.says("user", "somebody\n"), "another account"),
        (
            |place| place.fails("view", "1", "no network\n"),
            "cannot be read again",
        ),
    ];
    for (change, says) in changes {
        place.pull_request(&[]);
        place.says("user", "octo\n");
        let terminal = Terminal::open(place.command(&[]));
        assert!(
            terminal.shows("Type yes to post it: "),
            "{}",
            terminal.text()
        );
        change(&place);
        let (code, text) = terminal.types("yes\n");
        assert_eq!(code, 1, "{text}");
        assert!(text.contains(says), "{says}: {text}");
        assert_eq!(place.posted(), Vec::<Value>::new());
    }
}

#[test]
fn uncertain_findings_go_only_when_asked_for() {
    let place = Place::new();
    let mut unsure = finding(
        "correctness-3",
        "src/parse.rs",
        Some(3),
        "Maybe slow",
        "It loops twice.",
    );
    unsure["verdict"] = json!("uncertain");
    let mut wrong = finding(
        "correctness-4",
        "src/parse.rs",
        Some(1),
        "Refuted thing",
        "No.",
    );
    wrong["verdict"] = json!("refuted");
    place.result(json!({"uncertain": [unsure], "refuted": [wrong]}));
    let text = out(&place.alone(&[]));
    assert!(
        !text.contains("Maybe slow") && !text.contains("Refuted thing"),
        "{text}"
    );
    assert!(!text.contains("Two problems in the parser."), "{text}");
    assert!(
        text.contains("The summary of the run is left out"),
        "{text}"
    );
    assert!(text.contains("1 uncertain finding is not posted"), "{text}");
    let (code, text) = place.answers(&["--include-uncertain"], "yes\n");
    assert_eq!(code, 0, "{text}");
    assert!(!text.contains("Refuted thing"), "{text}");
    let review = place.posted().remove(0);
    let comments = review["comments"].as_array().unwrap();
    let marked: Vec<bool> = comments
        .iter()
        .map(|comment| comment["body"].as_str().unwrap().contains("**Uncertain**"))
        .collect();
    assert_eq!(marked, [false, true]);
    assert!(
        review["body"]
            .as_str()
            .unwrap()
            .contains("Two problems in the parser.")
    );
}

#[test]
fn it_refuses_with_the_reason() {
    let refuses = |change: &dyn Fn(&Place), says: &str| {
        let place = Place::new();
        change(&place);
        let (code, text) = place.ends(&[]);
        assert_ne!(code, 0, "{says}: {text}");
        assert!(text.contains(says), "{says}: {text}");
        assert_eq!(place.posted(), Vec::<Value>::new());
        assert!(!place.calls().contains("POST"));
    };
    refuses(
        &|place| place.says("list", "[]"),
        "no pull request for the branch feature in acme/app",
    );
    let two = |place: &Place| {
        let other = [
            ("number", json!(13)),
            ("url", json!("https://github.com/acme/app/pull/13")),
        ];
        let rows = json!([place.row(&[]), place.row(&other)]);
        place.says("list", &rows.to_string());
    };
    refuses(&two, "Several open pull requests");
    refuses(
        &|place| place.pull_request(&[("state", json!("CLOSED"))]),
        "#12 is closed",
    );
    refuses(
        &|place| place.pull_request(&[("state", json!("MERGED"))]),
        "#12 is merged",
    );
    let moved = |place: &Place| place.pull_request(&[("headRefOid", json!("c".repeat(40)))]);
    refuses(
        &moved,
        "The newest commit of the pull request #12 is cccccccccc",
    );
    refuses(
        &|place| fs::remove_file(place.gh.join("gh")).unwrap(),
        "gh was not found",
    );
    let signed_out =
        |place: &Place| place.fails("auth", "1", "You are not logged into any GitHub hosts\n");
    refuses(&signed_out, "gh is not signed in");
    let no_review = |place: &Place| {
        place.outcome(&json!({"v": 1, "outcome": "completed", "result": {"answer": 42}}));
    };
    refuses(&no_review, "is not a review");
    let none = |place: &Place| place.result(json!({"confirmed": []}));
    refuses(&none, "found nothing to say");
    let gone = |place: &Place| fs::rename(&place.run.repo, place.gh.join("moved")).unwrap();
    refuses(&gone, "The folder of this run is gone");
    let unreadable = |place: &Place| {
        fs::write(place.run.dir.join("posted-review.json"), "{").unwrap();
    };
    refuses(&unreadable, "cannot be read");
}

#[test]
fn a_run_that_is_not_over_is_refused() {
    let place = Place::new();
    let journal = place.run.dir.join("journal.jsonl");
    let text = fs::read_to_string(&journal).unwrap();
    let first = text.lines().next().unwrap();
    fs::write(&journal, format!("{first}\n")).unwrap();
    let (code, text) = place.ends(&[]);
    assert_eq!(code, 2, "{text}");
    assert!(text.contains("is not over"), "{text}");
    assert_eq!(place.calls(), "");
}

#[test]
fn a_branch_of_a_stranger_with_the_same_name_is_not_taken() {
    let place = Place::new();
    let fork = [
        ("number", json!(40)),
        ("url", json!("https://github.com/acme/app/pull/40")),
        ("headRefOid", json!("d".repeat(40))),
        ("isCrossRepository", json!(true)),
    ];
    let rows = json!([place.row(&fork), place.row(&[])]);
    place.says("list", &rows.to_string());
    let text = out(&place.alone(&[]));
    assert!(
        text.contains("#12 Add a parser") && !text.contains("#40"),
        "{text}"
    );
}

#[test]
fn what_models_wrote_calls_nobody_and_leaks_nothing() {
    let place = Place::new();
    let repo = place.run.repo.display().to_string();
    let home = place.run.temp.path().canonicalize().unwrap().join("home");
    let key = format!("ghp_{}", "a1B2".repeat(9));
    let split = format!("{}\u{200b}{}", &key[..12], &key[12..]);
    let detail = format!(
        "@octocat and @acme/team, see #1, GH-2, acme/app#3.\n```\n<b>bold</b> @breaks-out\n````\n<img src=x onerror=1>\nkey {split} end\nin {repo}/src/parse.rs and {}/notes.txt, ~/.ssh/id_rsa, /etc/passwd\nhid\u{202e}den",
        home.display()
    );
    let finding = finding(
        "correctness-1",
        "src/parse.rs",
        Some(2),
        "`@octocat` #1 <b>x</b>\n# big",
        &detail,
    );
    let outside = json!({"id": "correctness-2", "file": "/etc/hosts", "line": 3, "severity": "low",
        "title": "Elsewhere", "detail": "x", "suggestion": null});
    place.result(json!({"confirmed": [finding, outside], "summary": "Thanks @octocat"}));
    let (code, text) = place.answers(&[], "yes\n");
    assert_eq!(code, 0, "{text}");
    let review = place.posted().remove(0);
    let comment = review["comments"][0]["body"].as_str().unwrap();
    let body = review["body"].as_str().unwrap();
    for sent in [body, comment] {
        let open = outside_code(sent);
        for bad in ["@", "#", "<", "GH-"] {
            assert!(!open.contains(bad), "{bad} is open in {open}\nof\n{sent}");
        }
        for bad in [&key[..12], &split, "/etc", "id_rsa", "\u{202e}", "\u{200b}"] {
            assert!(!sent.contains(bad), "{bad} is in {sent}");
        }
        assert!(!sent.contains(&*home.display().to_string()) && !sent.contains(&repo));
    }
    assert!(
        comment.contains("in src/parse.rs and [path removed]"),
        "{comment}"
    );
    assert!(comment.contains("hidden\n"), "{comment}");
    assert!(comment.contains("@octocat and @acme/team"), "{comment}");
    assert!(body.contains("a file outside the repository"), "{body}");
}

/// What GitHub reads as Markdown: the text without code blocks and code spans, by the rules of
/// CommonMark.
fn outside_code(text: &str) -> String {
    let run = |line: &str| line.len() - line.trim_start_matches('`').len();
    let mut open = String::new();
    let mut fence = 0;
    for line in text.lines() {
        if fence > 0 {
            if run(line) >= fence && line.trim_start_matches('`').trim().is_empty() {
                fence = 0;
            }
            continue;
        }
        if run(line) >= 3 {
            fence = run(line);
            continue;
        }
        let mut rest = line;
        while let Some(at) = rest.find('`') {
            open.push_str(&rest[..at]);
            let marks = run(&rest[at..]);
            let after = &rest[at + marks..];
            let mut from = 0;
            let end = loop {
                let Some(next) = after[from..].find('`') else {
                    break None;
                };
                let length = run(&after[from + next..]);
                if length == marks {
                    break Some(from + next);
                }
                from += next + length;
            };
            rest = match end {
                Some(end) => &after[end + marks..],
                None => {
                    open.push_str(after);
                    ""
                }
            };
        }
        open.push_str(rest);
        open.push('\n');
    }
    assert_eq!(fence, 0, "a block is not closed: {text}");
    open
}

#[test]
fn there_is_no_way_around_the_question() {
    let place = Place::new();
    let output = place.alone(&["--yes"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(err(&output).contains("--yes"));
    assert_eq!(place.calls(), "");
    assert!(Path::new(&place.gh).is_dir());
}
