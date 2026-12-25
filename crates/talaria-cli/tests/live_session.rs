//! Live sessions against a running Hermes gateway. Ignored unless a person asks for them. A skip
//! is not a pass: with `TALARIA_LIVE_REQUIRE=1` a skip fails the test.
//!
//! Run by hand, one test at a time, with the gateway of the home named by `HERMES_HOME`:
//! `TALARIA_LIVE_REQUIRE=1 cargo test --release -p talaria-cli --test live_session -- --ignored
//! --nocapture --test-threads=1`

mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use hermes_client::{DiscoverOptions, EnsurePolicy, default_home, discover_with};
use support::{Launch, Terminal};

const ASK: &str = "Do not call any tools. What is 1234 plus 4321? Reply with only the number.";
const LONG_ASK: &str = "Do not call any tools. Write the integers from 1 to 200, each on its own line, then press Enter and on line 201 write only the four-digit string formed by placing 77 immediately before 31.";
const RM_ASK: &str =
    "Run this exact shell command and then tell me its exit code: rm -rf .pytest_cache";

const ROWS: u16 = 60;
const COLS: u16 = 160;
const ANSWER_LIMIT: Duration = Duration::from_secs(90);

fn hermes_home() -> PathBuf {
    std::env::var_os("HERMES_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(default_home)
}

/// The live admission reason, read through discovery that never starts a gateway.
fn gateway_skip_reason(home: &Path) -> Result<Option<String>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;
    runtime.block_on(async {
        let options = DiscoverOptions {
            control_timeout: Duration::from_secs(5),
            ensure: EnsurePolicy::Never,
        };
        discover_with(home, &options)
            .await
            .map(|endpoint| {
                println!(
                    "\n{}",
                    hermes_contract::pinned::gateway_version_line(
                        endpoint.code_version(),
                        endpoint.code_sha()
                    )
                );
                hermes_contract::pinned::live_test_skip(
                    endpoint.code_version(),
                    endpoint.code_sha(),
                    hermes_contract::pinned::live_exact(),
                )
            })
            .map_err(|error| {
                println!(
                    "\n{}",
                    hermes_contract::pinned::gateway_version_line(None, None)
                );
                error.to_string()
            })
    })
}

fn skip_reason(release_only: bool) -> Option<String> {
    if release_only && cfg!(debug_assertions) {
        return Some("this budget is measured on a release binary".into());
    }
    match gateway_skip_reason(&hermes_home()) {
        Err(reason) => Some(reason),
        Ok(reason) => reason,
    }
}

/// True when the test may run. A skip prints its reason and, when a live gateway is required,
/// fails the test.
fn begin(release_only: bool) -> bool {
    if let Some(reason) = skip_reason(release_only) {
        println!("LIVE_SESSION_RESULT: SKIPPED ({reason})");
        if std::env::var("TALARIA_LIVE_REQUIRE").ok().as_deref() == Some("1") {
            panic!("live test skipped: {reason}");
        }
        return false;
    }
    true
}

fn passed() {
    println!("LIVE_SESSION_RESULT: PASSED");
}

/// The binary in a pseudo-terminal, started in `project`, against the live gateway.
fn start(user_home: &Path, project: &Path, args: &[&str]) -> Terminal {
    Launch::new(user_home)
        .hermes_home(&hermes_home())
        .cwd(project)
        .size(ROWS, COLS)
        .answer_queries()
        .args(args)
        .spawn()
}

fn new_session(user_home: &Path, project: &Path) -> Terminal {
    let mut args = vec!["--no-ensure"];
    let profile = hermes_contract::pinned::live_profile();
    args.extend(["--profile", profile.as_str()]);
    start(user_home, project, &args)
}

fn type_line(terminal: &mut Terminal, text: &str) {
    terminal.type_keys(text);
    std::thread::sleep(Duration::from_millis(250));
    terminal.type_keys("\r");
}

fn lines_equal_to(text: &str, wanted: &str) -> usize {
    // Wide transcripts label the first reply row and indent its continuations.
    text.lines()
        .filter(|line| line.strip_prefix(" Hermes  ").unwrap_or(line).trim() == wanted)
        .count()
}

/// Wait until a line of the screen is exactly `wanted` (a reasoning line that mentions the
/// text does not count).
fn wait_for_line(terminal: &mut Terminal, wanted: &str, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if lines_equal_to(&terminal.screen_text(), wanted) > 0 {
            return true;
        }
        if terminal.exited() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    lines_equal_to(&terminal.screen_text(), wanted) > 0
}

fn status_working(text: &str) -> bool {
    text.lines()
        .rfind(|line| !line.trim().is_empty())
        .filter(|line| line.contains("approvals:"))
        .into_iter()
        .flat_map(|line| line.split(['│', '·']))
        .any(|part| {
            // The right-aligned folder shares the last segment, after the padding.
            let segment = part.trim().split("  ").next().unwrap_or_default();
            segment.split_once(' ').is_some_and(|(count, state)| {
                state == "working" && count.parse::<u64>().is_ok_and(|n| n > 0)
            })
        })
}

fn wait_working(terminal: &mut Terminal, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if status_working(&terminal.screen_text()) {
            return true;
        }
        if terminal.exited() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    status_working(&terminal.screen_text())
}

/// Wait until the status line has not shown active work for this long.
fn wait_idle(terminal: &mut Terminal, quiet: Duration, limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    let mut idle_since: Option<Instant> = None;
    while Instant::now() < deadline {
        if status_working(&terminal.screen_text()) {
            idle_since = None;
        } else {
            let since = *idle_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= quiet {
                return true;
            }
        }
        if terminal.exited() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

/// Type `/quit`, wait for the exit and return the screen. The session id of the resume hint is
/// in the text.
fn quit(mut terminal: Terminal) -> support::Screen {
    type_line(&mut terminal, "/quit");
    terminal.finish(Duration::from_secs(20))
}

/// The id after `talaria --resume ` in the resume hint.
fn resume_id(text: &str) -> String {
    let marker = "talaria --resume ";
    let start = text
        .find(marker)
        .unwrap_or_else(|| panic!("no resume hint in the output:\n{text}"))
        + marker.len();
    text[start..]
        .split_whitespace()
        .next()
        .unwrap_or_else(|| panic!("the resume hint has no id:\n{text}"))
        .to_owned()
}

fn resume_args<'a>(id: &'a str, profile: &'a str) -> Vec<&'a str> {
    vec!["--resume", id, "--no-ensure", "--profile", profile]
}

#[ignore = "needs a running gateway"]
#[test]
fn new_ask_quit_resume_roundtrip() {
    if !begin(false) {
        return;
    }
    let user_home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");

    let mut first = new_session(user_home.path(), project.path());
    assert!(first.wait_first_frame(Duration::from_secs(5)).is_some());
    type_line(&mut first, ASK);
    assert!(
        wait_for_line(&mut first, "5555", ANSWER_LIMIT),
        "no answer:\n{}",
        first.screen_text()
    );
    assert!(wait_idle(
        &mut first,
        Duration::from_secs(2),
        Duration::from_secs(30)
    ));
    let before_quit = first.screen_text();
    assert_eq!(
        lines_equal_to(&before_quit, "5555"),
        1,
        "the answer must be shown once:\n{before_quit}"
    );
    let screen = quit(first);
    assert_eq!(screen.exit_code, Some(0), "{}", screen.text);
    assert!(
        screen.text.contains("Resume this session with:"),
        "{}",
        screen.text
    );
    let id = resume_id(&screen.text);

    let profile = hermes_contract::pinned::live_profile();
    let mut resumed = start(
        user_home.path(),
        project.path(),
        &resume_args(&id, &profile),
    );
    assert!(
        resumed.wait_for_text("Resumed:", Duration::from_secs(30)),
        "{}",
        resumed.screen_text()
    );
    // The heading can be drawn a frame before the history below it.
    assert!(
        resumed.wait_for_text(ASK, Duration::from_secs(10))
            && wait_for_line(&mut resumed, "5555", Duration::from_secs(10)),
        "{}",
        resumed.screen_text()
    );
    assert_eq!(
        lines_equal_to(&resumed.screen_text(), "5555"),
        1,
        "the resumed transcript must hold the answer once:\n{}",
        resumed.screen_text()
    );
    let screen = quit(resumed);
    assert_eq!(screen.exit_code, Some(0), "{}", screen.text);
    assert_eq!(resume_id(&screen.text), id, "the same session");

    // Continue finds the same session in this folder, which also shows the gateway recorded the
    // working folder of the new session.
    let mut args = vec!["-c", "--no-ensure"];
    let profile = hermes_contract::pinned::live_profile();
    args.extend(["--profile", profile.as_str()]);
    let mut continued = start(user_home.path(), project.path(), &args);
    assert!(
        continued.wait_for_text("Resumed:", Duration::from_secs(30)),
        "{}",
        continued.screen_text()
    );
    let screen = quit(continued);
    assert_eq!(resume_id(&screen.text), id, "continue found the session");
    passed();
}

#[ignore = "needs a running gateway"]
#[test]
fn quit_mid_turn_leaves_the_turn_running() {
    if !begin(false) {
        return;
    }
    let user_home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");

    let mut session = new_session(user_home.path(), project.path());
    assert!(session.wait_first_frame(Duration::from_secs(5)).is_some());
    type_line(&mut session, LONG_ASK);
    assert!(
        wait_working(&mut session, Duration::from_secs(60)),
        "the turn never showed as working:\n{}",
        session.screen_text()
    );
    let screen = quit(session);
    assert_eq!(screen.exit_code, Some(0), "{}", screen.text);
    assert!(
        screen
            .text
            .contains("The agent is still working on it in the background."),
        "{}",
        screen.text
    );
    let id = resume_id(&screen.text);

    let profile = hermes_contract::pinned::live_profile();
    let mut resumed = start(
        user_home.path(),
        project.path(),
        &resume_args(&id, &profile),
    );
    assert!(
        wait_for_line(&mut resumed, "7731", ANSWER_LIMIT),
        "the answer is not there on resume:\n{}",
        resumed.screen_text()
    );
    let text = resumed.screen_text();
    assert_eq!(
        lines_equal_to(&text, "7731"),
        1,
        "the sum must appear on one line:\n{text}"
    );
    let _ = quit(resumed);
    passed();
}

#[ignore = "needs a running gateway"]
#[test]
fn continue_in_a_fresh_folder_is_refused() {
    if !begin(false) {
        return;
    }
    let user_home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    let mut args = vec!["-c", "--no-ensure"];
    let profile = hermes_contract::pinned::live_profile();
    args.extend(["--profile", profile.as_str()]);
    let terminal = start(user_home.path(), project.path(), &args);
    let screen = terminal.finish(Duration::from_secs(30));
    assert!(
        screen
            .text
            .contains("talaria: no earlier session found for this folder."),
        "{}",
        screen.text
    );
    assert!(screen.text.contains("Next step:"), "{}", screen.text);
    assert_eq!(screen.exit_code, Some(1), "{}", screen.text);
    passed();
}

#[ignore = "needs a running gateway"]
#[test]
fn approval_card_answers_rm_rf_pytest_cache() {
    if !begin(false) {
        return;
    }
    let user_home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");
    let cache = project.path().join(".pytest_cache");
    std::fs::create_dir(&cache).expect("cache");
    std::fs::write(cache.join("x"), "x").expect("cache file");

    let mut session = new_session(user_home.path(), project.path());
    assert!(session.wait_first_frame(Duration::from_secs(5)).is_some());
    // A first turn, so the approval comes on the second turn (the interrupt must carry the
    // right turn number there).
    type_line(&mut session, "Reply with only the word OK.");
    assert!(session.wait_for_text("OK", ANSWER_LIMIT));
    assert!(wait_idle(
        &mut session,
        Duration::from_secs(2),
        Duration::from_secs(30)
    ));

    // Second turn: Ctrl+C with the card open denies, then interrupts; the folder stays.
    type_line(&mut session, RM_ASK);
    assert!(
        session.wait_for_text("1. Allow once", ANSWER_LIMIT),
        "no approval card:\n{}",
        session.screen_text()
    );
    assert!(session.screen_text().contains(".pytest_cache"));
    session.type_keys("\u{3}");
    assert!(
        wait_idle(
            &mut session,
            Duration::from_secs(4),
            Duration::from_secs(60)
        ),
        "the turn did not end after Ctrl+C:\n{}",
        session.screen_text()
    );
    assert!(cache.exists(), "a denied command must not run");

    // Third turn: approve with Enter (the highlight starts on `once`); the folder goes.
    type_line(&mut session, RM_ASK);
    assert!(
        session.wait_for_text("1. Allow once", ANSWER_LIMIT),
        "no second approval card:\n{}",
        session.screen_text()
    );
    std::thread::sleep(Duration::from_millis(300));
    session.type_keys("\r");
    let deadline = Instant::now() + ANSWER_LIMIT;
    while cache.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(250));
    }
    assert!(!cache.exists(), "the approved command did not run");
    let _ = quit(session);
    passed();
}

#[ignore = "needs a running gateway; measured on a release binary"]
#[test]
fn launch_to_usable_composer_within_budget() {
    if !begin(true) {
        return;
    }
    let user_home = tempfile::tempdir().expect("home");
    let mut samples = Vec::new();
    for round in 0..16 {
        let project = tempfile::tempdir().expect("project");
        let mut terminal = Launch::new(user_home.path())
            .hermes_home(&hermes_home())
            .cwd(project.path())
            .size(48, 160)
            .answer_queries()
            .args(&[
                "--no-ensure",
                "--profile",
                &hermes_contract::pinned::live_profile(),
            ])
            .spawn();
        let first = terminal
            .wait_first_frame(Duration::from_secs(5))
            .unwrap_or_else(|| panic!("launch {round} drew nothing:\n{}", terminal.screen_text()));
        let _ = quit(terminal);
        if round > 0 {
            samples.push(first);
        }
    }
    samples.sort();
    let median = samples[samples.len() / 2];
    let slowest = samples.iter().copied().max().unwrap_or(Duration::ZERO);
    println!("launch to first frame: median {median:?}, slowest {slowest:?}");
    assert!(
        slowest <= Duration::from_millis(200),
        "slowest launch {slowest:?} (median {median:?})"
    );
    passed();
}

#[ignore = "needs a running gateway"]
#[test]
fn interrupt_and_resume_list() {
    if !begin(false) {
        return;
    }
    let user_home = tempfile::tempdir().expect("home");
    let project = tempfile::tempdir().expect("project");

    let mut session = new_session(user_home.path(), project.path());
    assert!(session.wait_first_frame(Duration::from_secs(5)).is_some());
    type_line(&mut session, "Reply with only the word OK.");
    assert!(
        wait_for_line(&mut session, "OK", ANSWER_LIMIT),
        "missing initial reply before interrupt:\n{}",
        session.screen_text()
    );
    assert!(wait_idle(
        &mut session,
        Duration::from_secs(2),
        Duration::from_secs(30)
    ));

    // Second turn: Esc stops a long answer.
    type_line(
        &mut session,
        "Count from 1 to 2000, one number per line, and do not stop early.",
    );
    assert!(
        wait_working(&mut session, Duration::from_secs(60)),
        "{}",
        session.screen_text()
    );
    std::thread::sleep(Duration::from_secs(2));
    // The first Esc only asks for confirmation; the second interrupts.
    session.type_keys("\u{1b}");
    std::thread::sleep(Duration::from_millis(300));
    session.type_keys("\u{1b}");
    assert!(
        session.wait_for_text("Interrupted", Duration::from_secs(30)),
        "Esc twice did not interrupt the turn:\n{}",
        session.screen_text()
    );
    assert!(
        wait_idle(
            &mut session,
            Duration::from_secs(3),
            Duration::from_secs(30)
        ),
        "the turn still shows as working after Esc:\n{}",
        session.screen_text()
    );
    let screen = quit(session);
    assert_eq!(screen.exit_code, Some(0), "{}", screen.text);
    let id = resume_id(&screen.text);

    // The list: print what it shows, check the session is on it, and cancel.
    let mut list = start(
        user_home.path(),
        project.path(),
        &[
            "--resume",
            "--no-ensure",
            "--profile",
            &hermes_contract::pinned::live_profile(),
        ],
    );
    assert!(
        list.wait_for_text("Number or id", Duration::from_secs(30)),
        "{}",
        list.screen_text()
    );
    let observed = list.screen_text();
    println!("resume list:\n{observed}");
    assert!(
        observed.contains(&id),
        "the interrupted session is not on the list:\n{observed}"
    );
    list.type_keys("\r");
    let screen = list.finish(Duration::from_secs(20));
    assert!(screen.text.contains("Cancelled."), "{}", screen.text);
    assert_eq!(screen.exit_code, Some(0), "{}", screen.text);
    passed();
}

#[test]
fn reply_matching_requires_the_whole_answer() {
    let text = " You     OK\n Hermes  OK\n Hermes  not OK\n         7731\n│ › OK │";
    assert_eq!(lines_equal_to(text, "OK"), 1);
    assert_eq!(lines_equal_to(text, "7731"), 1);
    assert_eq!(lines_equal_to(" Hermes  5555\n Hermes  5555", "5555"), 2);
}

#[test]
fn status_working_reads_status_bar_not_prose() {
    assert!(status_working(
        " profile fixture · approvals: manual · ctx 2%  ───── · 1 working          …/project"
    ));
    assert!(!status_working(" Hermes  1 working"));
    assert!(!status_working(
        " approvals: manual · 0 working    …/project"
    ));
    assert!(!status_working(" approvals: manual · 1 working directory"));
    assert!(!status_working(" approvals: manual · ctx 1%    1 working"));
    assert!(!status_working(
        "The working directory is /tmp\n minimax-m3.1-flash │ approvals: manual │ ctx 1%"
    ));
    assert!(status_working(
        "prose\n minimax-m3.1-flash │ approvals: manual │ 1 working"
    ));
}
