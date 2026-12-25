use crate::support;

// The mock gateway lives with the application crate's tests; the binary tests reach it through
// this include and use its standalone mode.
use crate::mock_gateway;

use std::path::Path;
use std::time::{Duration, Instant};

use mock_gateway::{Behavior, Fixture, StandaloneGateway, WrittenKind, fixture_events, list_row};
use support::{Launch, Terminal, cooked_mode, local_flags, signal};

const FIRST_FRAME_BOUND: Duration = Duration::from_millis(500);
const COMPOSER_ROW: &str = "Type a message";

/// Type a line and press Enter once the text is on the screen. Text that arrives in one burst is
/// a paste to the composer, and an Enter inside the burst is part of it and adds a line, so a
/// person's separate Enter is sent separately here too.
fn type_line(terminal: &mut Terminal, text: &str) {
    terminal.type_keys(text);
    assert!(
        terminal.wait_for_text(text, Duration::from_secs(10)),
        "{text:?} was not drawn:\n{}",
        terminal.screen_text()
    );
    press_enter(terminal);
}

fn press_enter(terminal: &mut Terminal) {
    std::thread::sleep(Duration::from_millis(250));
    terminal.type_keys("\r");
}

fn home() -> tempfile::TempDir {
    tempfile::tempdir().expect("home")
}

fn non_empty_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .collect()
}

fn assert_restored(screen: &support::Screen) {
    assert!(
        cooked_mode(&screen.termios),
        "line editing and echo are not back on: {:?}\n{}",
        local_flags(&screen.termios),
        screen.text
    );
    assert!(
        !screen.text.contains(COMPOSER_ROW) && !screen.text.contains("Connecting"),
        "the composer was left on the screen:\n{}",
        screen.text
    );
}

fn first_frame(terminal: &mut Terminal) -> Duration {
    terminal
        .wait_first_frame(Duration::from_secs(3))
        .unwrap_or_else(|| {
            panic!(
                "no frame was drawn:\n{}",
                String::from_utf8_lossy(&terminal.raw_output())
            )
        })
}

/// Check that the first frame comes within its limit. A busy machine can hold up any one launch,
/// while a program that is too slow is too slow every time. So a late one is followed by more
/// launches with a gateway of their own, 20 at most, until one is in time.
fn drawn_in_time(elapsed: Duration, args: &[&str]) {
    let mut fastest = elapsed;
    for _ in 1..20 {
        if fastest < FIRST_FRAME_BOUND {
            break;
        }
        let home = home();
        let _gateway = StandaloneGateway::start(home.path());
        let mut terminal = Launch::new(home.path()).args(args).spawn();
        fastest = fastest.min(first_frame(&mut terminal));
    }
    assert!(
        fastest < FIRST_FRAME_BOUND,
        "the first frame took {fastest:?}"
    );
}

/// Check that a frame was drawn before the program asked anyone anything.
///
/// The program is stopped as soon as `asked` is true, and what it had written by then is still
/// in the terminal. So it does not matter how late this test gets to read it.
fn frame_came_before(asked: impl Fn() -> bool, terminal: &mut Terminal, whom: &str) {
    use rustix::process::{Pid, Signal, kill_process};

    let pid = i32::try_from(terminal.pid()).ok().and_then(Pid::from_raw);
    let pid = pid.expect("process id");
    let started = Instant::now();
    while !asked() {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{whom} was never asked"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    kill_process(pid, Signal::STOP).expect("stop the program");
    let drawn = terminal.wait_first_frame(Duration::from_secs(3)).is_some();
    kill_process(pid, Signal::CONT).expect("continue the program");
    assert!(drawn, "{whom} was asked before the first frame");
}

#[test]
fn not_a_terminal_exits_2_without_escape_bytes() {
    let home = home();
    let output = support::captured(support::talaria(&[], home.path()), Duration::from_secs(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert_eq!(
        stderr,
        "talaria: a terminal is required on standard input and standard output.\n\
         Next step: Run it in a terminal pane, or use talaria -p \"<prompt>\" in scripts.\n"
    );
    assert_eq!(
        stderr
            .bytes()
            .filter(|byte| *byte < 0x20 && *byte != b'\n')
            .count(),
        0
    );
    assert!(output.stdout.is_empty(), "stdout");
}

#[test]
fn no_gateway_exits_1_after_restoring_the_terminal() {
    let home = home();
    let screen = support::pty_run(
        &["--no-ensure"],
        home.path(),
        30,
        100,
        "",
        Duration::from_secs(5),
    );
    assert_eq!(
        screen.exit_code,
        Some(1),
        "{}\n{:?}",
        screen.text,
        screen.signal
    );
    assert!(screen.signal.is_none(), "{:?}", screen.signal);
    assert_restored(&screen);
    let lines = non_empty_lines(&screen.text);
    assert!(lines.len() >= 2, "{}", screen.text);
    let tail = &lines[lines.len() - 2..];
    assert!(tail[0].starts_with("talaria: "), "{}", screen.text);
    assert!(tail[1].starts_with("Next step: "), "{}", screen.text);
    assert!(!screen.text.contains('\u{1b}'), "{}", screen.text);
}

#[test]
fn recording_over_an_existing_file_fails_before_the_terminal_is_touched() {
    let home = home();
    let record = home.path().join("session.jsonl");
    std::fs::write(&record, "already\n").expect("record");
    let record_text = record.to_str().expect("utf8");

    let existing = support::captured(
        support::talaria(&["--no-ensure", "--record", record_text], home.path()),
        Duration::from_secs(2),
    );
    let stderr = String::from_utf8_lossy(&existing.stderr);
    assert_eq!(existing.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("the recording file already exists."),
        "{stderr}"
    );
    assert!(!stderr.contains("Connecting"), "{stderr}");
    assert_eq!(std::fs::read_to_string(&record).expect("kept"), "already\n");

    let mut terminal = Launch::new(home.path())
        .args(&["--no-ensure", "--record", record_text])
        .spawn();
    let exit = terminal.wait_exit(Duration::from_secs(3));
    assert_eq!(exit.code, Some(1), "{}", terminal.screen_text());
    terminal.settle();
    let raw = String::from_utf8_lossy(&terminal.raw_output()).into_owned();
    assert!(raw.contains("the recording file already exists."), "{raw}");
    assert!(
        !raw.contains("Connecting") && !raw.contains(COMPOSER_ROW),
        "a frame was drawn: {raw}"
    );
}

#[test]
fn first_frame_before_the_gateway_answers_and_typing_is_kept() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_delay("session.create", Some(Duration::from_secs(3)));

    let mut terminal = Launch::new(home.path()).args(&["--no-ensure"]).spawn();
    frame_came_before(
        || gateway.first_control_connection_at().is_some(),
        &mut terminal,
        "the gateway",
    );
    let elapsed = first_frame(&mut terminal);
    assert!(
        terminal.screen_text().contains("Connecting"),
        "first frame missing after {elapsed:?}:\n{}",
        terminal.screen_text()
    );
    drawn_in_time(elapsed, &["--no-ensure"]);

    // Typed after raw mode is on, so the terminal's own echo cannot show or eat it.
    terminal.type_keys("hello");
    assert!(
        terminal.wait_for_text("hello", Duration::from_secs(1)),
        "typed text was dropped:\n{}",
        terminal.screen_text()
    );
    press_enter(&mut terminal);

    let create = gateway
        .wait_request("session.create", 0, Duration::from_secs(3))
        .expect("the binary never asked the gateway to create a session");
    assert!(
        gateway.requests("prompt.submit").is_empty(),
        "a prompt was sent before the session existed"
    );

    let submit = gateway
        .wait_request("prompt.submit", 0, Duration::from_secs(8))
        .expect("the held prompt never reached the gateway");
    assert_eq!(submit.params["text"], "hello");
    let answered = gateway
        .written()
        .into_iter()
        .find(|frame| frame.kind == WrittenKind::Reply && frame.method == "session.create")
        .expect("create reply");
    assert!(
        submit.at >= answered.at,
        "the held prompt went out before the session opened"
    );
    assert!(
        answered.at.duration_since(create.at) >= Duration::from_millis(2900),
        "the mock answered early"
    );

    type_line(&mut terminal, "/quit");
    let screen = terminal.finish(Duration::from_secs(5));
    assert_eq!(screen.exit_code, Some(0), "{}", screen.text);
}

#[test]
fn continue_asks_git_for_the_top_level_after_the_first_frame() {
    let home = home();
    let bin = home.path().join("bin");
    std::fs::create_dir(&bin).expect("bin");
    let log = bin.join("git.log");
    mock_gateway::write_logging_stand_in(&bin, "git", &log, "echo /work/proj");
    let git = support::FileWatch::start(&log);
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_delay("session.resume", Some(Duration::from_secs(3)));

    let mut terminal = Launch::new(home.path())
        .args(&["--no-ensure", "-c"])
        .path_prefix(&bin)
        .spawn();
    frame_came_before(
        || git.seen_at().is_some() || gateway.first_control_connection_at().is_some(),
        &mut terminal,
        "git or the gateway",
    );
    let elapsed = first_frame(&mut terminal);
    drawn_in_time(elapsed, &["--no-ensure", "-c"]);

    let resume = gateway
        .wait_request("session.resume", 0, Duration::from_secs(3))
        .expect("the binary never asked the gateway to resume");
    let called = (0..300)
        .find_map(|_| {
            git.seen_at().or_else(|| {
                std::thread::sleep(Duration::from_millis(10));
                None
            })
        })
        .expect("git was never called");
    assert!(
        called < resume.at + Duration::from_secs(2),
        "git waited for the gateway's answer"
    );
    assert_eq!(resume.params["workspace"], "/work/proj");
    assert_eq!(resume.params["latest"], "tui");

    type_line(&mut terminal, "/quit");
    let screen = terminal.finish(Duration::from_secs(8));
    assert_eq!(screen.exit_code, Some(0), "{}", screen.text);
    gateway.assert_no_violations();
}

#[test]
fn quit_restores_terminal_and_prints_resume_hint() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    gateway.replay_after("prompt.submit", fixture_events(Fixture::PlainAnswer));

    let mut terminal = Launch::new(home.path())
        .args(&["--no-ensure", "--profile", "fixture"])
        .spawn();
    first_frame(&mut terminal);
    type_line(&mut terminal, "What files are in this directory?");
    let submit = gateway
        .wait_request("prompt.submit", 0, Duration::from_secs(5))
        .unwrap_or_else(|| panic!("no prompt was sent:\n{}", terminal.screen_text()));
    assert_eq!(submit.params["text"], "What files are in this directory?");
    assert!(
        terminal.wait_for_text("pong", Duration::from_secs(5)),
        "the answer never reached the screen:\n{}",
        terminal.screen_text()
    );

    type_line(&mut terminal, "/quit");
    let screen = terminal.finish(Duration::from_secs(5));
    assert_eq!(
        screen.exit_code,
        Some(0),
        "{}\n{}\n{:?}",
        screen.text,
        screen.termios,
        screen.signal
    );
    assert_restored(&screen);
    let lines = non_empty_lines(&screen.text);
    assert!(lines.len() >= 3, "{}", screen.text);
    assert_eq!(
        lines[lines.len() - 3..],
        [
            "Resume this session with:",
            "  talaria --resume stored-1 --profile fixture",
            "  talaria -c opens the newest session in this folder.",
        ],
        "{}",
        screen.text
    );
    assert!(!screen.text.contains('\u{1b}'), "{}", screen.text);

    let detaches = gateway.detaches();
    assert_eq!(detaches.len(), 1, "{detaches:?}");
    assert_eq!(detaches[0].session_id, "local-session-1");
    assert_eq!(detaches[0].subscription_id, "sub-1");
    assert!(!detaches[0].had_end_reason);
    assert!(detaches[0].at >= gateway.submissions()[0].at);
    gateway.assert_no_violations();
}

#[test]
fn a_collapsed_paste_reaches_each_skill_as_multiline_text() {
    for (args, prefix, expected_prefix) in [
        (
            &["--no-ensure"][..],
            "/fixture-skill-1 inspect ",
            "fixture-skill-1 inspect ",
        ),
        (
            &["--no-ensure", "--hyper"][..],
            "Inspect this output: ",
            "talaria-workflows Inspect this output: ",
        ),
    ] {
        let home = home();
        let gateway = StandaloneGateway::start(home.path());
        let mut terminal = Launch::new(home.path()).args(args).answer_queries().spawn();
        // Paste chips belong to an open session. The creation request can precede its first frame.
        assert!(
            terminal.wait_for_text("approvals: manual", Duration::from_secs(5)),
            "{}",
            terminal.screen_text()
        );
        let paste = "error α\r\n\tfirst detail\nsecond detail\nthird detail\nlast detail";
        terminal.type_keys(&format!("{prefix}\x1b[200~{paste}\x1b[201~"));
        assert!(
            terminal.wait_for_text("[Pasted text #1 +5 lines]", Duration::from_secs(5)),
            "paste did not reach the composer:\n{}",
            terminal.screen_text()
        );
        assert!(
            gateway.requests("slash.exec").is_empty(),
            "paste submitted on its own"
        );
        terminal.type_keys("\r");
        let request = gateway
            .wait_request("slash.exec", 0, Duration::from_secs(5))
            .unwrap_or_else(|| panic!("skill was not dispatched:\n{}", terminal.screen_text()));
        let command = request.params["command"].as_str().expect("skill command");
        let expected = format!("{expected_prefix}{}", paste.replace("\r\n", "\n"));
        assert!(
            command.starts_with(&expected),
            "submitted skill command was {command:?}"
        );
    }
}

/// Start the binary against a gateway that never answers the create, wait until it has asked,
/// send the signal to the binary itself, and read how it ended.
fn signalled(name: &str) -> support::Screen {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    gateway.set_behavior("session.create", Behavior::Silent);
    let mut terminal = Launch::new(home.path()).args(&["--no-ensure"]).spawn();
    first_frame(&mut terminal);
    gateway
        .wait_request("session.create", 0, Duration::from_secs(3))
        .unwrap_or_else(|| {
            panic!(
                "the binary never reached the gateway:\n{}",
                terminal.screen_text()
            )
        });
    signal(terminal.pid(), name);
    terminal.finish(Duration::from_secs(5))
}

#[test]
fn sigterm_restores_the_terminal_and_exits_143() {
    let screen = signalled("-TERM");
    assert_eq!(screen.exit_code, Some(143), "{}", screen.text);
    assert!(
        screen.signal.is_none(),
        "the process died by the signal instead of restoring the terminal: {:?}",
        screen.signal
    );
    assert_restored(&screen);
}

#[test]
fn sighup_restores_the_terminal_and_exits_129() {
    let screen = signalled("-HUP");
    assert_eq!(screen.exit_code, Some(129), "{}", screen.text);
    assert!(
        screen.signal.is_none(),
        "the process died by the signal instead of restoring the terminal: {:?}",
        screen.signal
    );
    assert_restored(&screen);
}

fn list_gateway(home: &Path) -> StandaloneGateway {
    let gateway = StandaloneGateway::start(home);
    gateway.set_list_rows(
        "live",
        vec![list_row(
            "local-session-9",
            "Earlier work",
            None,
            Some("minimax-m3.1-flash"),
            4,
            false,
        )],
    );
    gateway
}

#[test]
fn sigint_at_the_resume_list_ends_the_process_by_the_signal() {
    let home = home();
    let gateway = list_gateway(home.path());
    let script = format!(
        "{} --no-ensure --resume; echo status=$?",
        env!("CARGO_BIN_EXE_talaria")
    );
    let mut terminal = Launch::new(home.path()).script(&script).spawn();
    assert!(
        terminal.wait_for_text("Number or id (Enter to cancel):", Duration::from_secs(5)),
        "the list never asked for a choice:\n{}",
        terminal.screen_text()
    );
    assert!(terminal.screen_text().contains("Earlier work"));

    // A terminal interrupt would reach the shell as well and end the script; the signal goes
    // to the binary alone, as it does for a job a shell started in the foreground.
    let shell = terminal.pid();
    let children = terminal.children_of(shell);
    assert_eq!(
        children.len(),
        1,
        "expected the binary under the shell: {children:?}"
    );
    signal(children[0], "-INT");

    assert!(
        terminal.wait_for_text("status=130", Duration::from_secs(3)),
        "the shell did not report the signal:\n{}",
        terminal.screen_text()
    );
    let screen = terminal.finish(Duration::from_secs(3));
    assert_eq!(screen.exit_code, Some(0), "{}", screen.text);
    assert!(
        gateway.requests("session.create").is_empty()
            && gateway.requests("session.resume").is_empty(),
        "no session should have been opened"
    );
}

#[test]
fn collapsed_paste_stays_compact_inline_and_is_searchable_in_the_transcript() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    let mut terminal = Launch::new(home.path())
        .args(&["--no-ensure"])
        .answer_queries()
        .spawn();
    gateway
        .wait_request("session.create", 0, Duration::from_secs(5))
        .expect("session creation");

    let paste = "first detail\nerror α\n\tthe search needle\nfourth detail\nlast detail";
    assert!(
        terminal.wait_for_text("approvals: manual", Duration::from_secs(5)),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys(&format!("\x1b[200~{paste}\x1b[201~"));
    let label = "[Pasted text #1 +5 lines]";
    assert!(
        terminal.wait_for_text(label, Duration::from_secs(5)),
        "{}",
        terminal.screen_text()
    );
    terminal.type_keys("\r");
    let submitted = gateway
        .wait_request("prompt.submit", 0, Duration::from_secs(5))
        .expect("submitted paste");
    assert_eq!(submitted.params["text"], paste);
    assert!(
        terminal.wait_for_text(&format!("You     {label}"), Duration::from_secs(5)),
        "{}",
        terminal.screen_text()
    );
    assert!(!terminal.screen_text().contains("the search needle"));

    terminal.type_keys("\x0f");
    assert!(terminal.wait_for_text("the search needle", Duration::from_secs(5)));
    terminal.type_keys("/");
    assert!(terminal.wait_for_text("/▏", Duration::from_secs(5)));
    terminal.type_keys("\x1b[200~search needle\x1b[201~");
    assert!(terminal.wait_for_text("/search needle", Duration::from_secs(5)));
    terminal.type_keys("\r");
    assert!(
        terminal.wait_for_text("\"search needle\" 1 of 1", Duration::from_secs(5)),
        "{}",
        terminal.screen_text()
    );
}

#[test]
fn startup_shortcuts_survive_a_catalog_warning_until_the_first_message() {
    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    // Connection and foreground-session refreshes can both ask for this catalogue.
    for _ in 0..2 {
        gateway.push_matched_result(
            "commands.catalog",
            serde_json::json!({"session_id": mock_gateway::SESSION_ID}),
            serde_json::json!({
                "pairs": [["/plan", "Plan"]],
                "warning": "slash command /plan unavailable — name taken by built-in; use /skill plan"
            }),
        );
    }
    let mut terminal = Launch::new(home.path())
        .size(36, 130)
        .args(&[
            "--no-ensure",
            "--model",
            "muse-spark-1.3-contributor",
            "--effort",
            "max",
        ])
        .answer_queries()
        .spawn();
    let limit = Duration::from_secs(5);
    let warning = "Use /skill plan";
    let provider_shortcut = "Connect a model provider";
    let check_opening = |screen: &str| {
        for label in [
            warning,
            "skill.",
            "no provider configured",
            "/providers",
            provider_shortcut,
            "Resume a session",
            "Check gateway and providers",
            "Browse workflows",
            "New conversation",
        ] {
            assert!(screen.contains(label), "missing {label:?}:\n{screen}");
        }
        assert!(!screen.contains("Choose a model"), "{screen}");
    };
    // The mock's empty model.options reply and the commands.catalog warning arrive independently.
    assert!(
        terminal.wait_for_text(warning, limit) && terminal.wait_for_text(provider_shortcut, limit),
        "{}",
        terminal.screen_text()
    );
    terminal.settle();
    check_opening(&terminal.screen_text());

    terminal.type_keys("\x1bd"); // Alt+D opens the full-screen workspace.
    assert!(
        terminal.wait_for_text("Work", limit),
        "{}",
        terminal.screen_text()
    );
    check_opening(&terminal.screen_text());

    type_line(&mut terminal, "hello");
    gateway
        .wait_request("prompt.submit", 0, limit)
        .expect("submitted message");
    assert!(
        terminal.wait_for_text("You", limit),
        "{}",
        terminal.screen_text()
    );
    let screen = terminal.screen_text();
    assert!(
        screen.contains(warning)
            && !screen.contains(provider_shortcut)
            && !screen.contains("Browse workflows"),
        "{screen}"
    );
}

#[test]
fn ctrl_o_close_redraws_inline_composer_immediately() {
    let home = home();
    let _gateway = StandaloneGateway::start(home.path());
    let mut terminal = Launch::new(home.path())
        .size(41, 145)
        .args(&["--no-ensure"])
        .spawn();
    assert!(
        terminal.wait_for_text(COMPOSER_ROW, Duration::from_secs(5)),
        "inline composer never appeared:\n{}",
        terminal.screen_text()
    );
    terminal.settle();

    terminal.type_keys("\x0f");
    assert!(
        terminal.wait_for_text("Transcript · ", Duration::from_secs(2)),
        "Ctrl+O did not open the transcript pager:\n{}",
        terminal.screen_text()
    );
    terminal.settle();

    terminal.type_keys("\x0f");
    terminal.settle();
    assert!(
        terminal.screen_text().contains(COMPOSER_ROW),
        "closing transcript with Ctrl+O did not redraw the inline composer:\n{}",
        terminal.screen_text()
    );

    type_line(&mut terminal, "/quit");
    let screen = terminal.finish(Duration::from_secs(5));
    assert_eq!(screen.exit_code, Some(0), "{}", screen.text);
}

#[test]
fn ctrl_o_close_redraws_workspace_composer_immediately() {
    let home = home();
    let _gateway = StandaloneGateway::start(home.path());
    let mut terminal = Launch::new(home.path())
        .size(41, 145)
        .args(&["--no-ensure"])
        .spawn();
    assert!(
        terminal.wait_for_text(COMPOSER_ROW, Duration::from_secs(5)),
        "inline composer never appeared:\n{}",
        terminal.screen_text()
    );
    terminal.settle();

    terminal.type_keys("\x1bd");
    assert!(
        terminal.wait_for_text("Work", Duration::from_secs(2)),
        "Alt+D did not open the workspace layout:\n{}",
        terminal.screen_text()
    );
    terminal.settle();

    terminal.type_keys("\x0f");
    assert!(
        terminal.wait_for_text("Transcript · ", Duration::from_secs(2)),
        "Ctrl+O did not open the transcript pager:\n{}",
        terminal.screen_text()
    );
    terminal.settle();

    terminal.type_keys("\x0f");
    terminal.settle();
    assert!(
        terminal.screen_text().contains(COMPOSER_ROW),
        "closing transcript with Ctrl+O did not redraw the workspace composer:\n{}",
        terminal.screen_text()
    );

    type_line(&mut terminal, "/quit");
    let screen = terminal.finish(Duration::from_secs(5));
    assert_eq!(screen.exit_code, Some(0), "{}", screen.text);
}

#[test]
fn kanban_footer_clicks_open_edit_and_close_the_filter() {
    use serde_json::json;
    use unicode_width::UnicodeWidthStr;

    let home = home();
    let gateway = StandaloneGateway::start(home.path());
    gateway.configure_rest_route("GET", "/api/plugins/kanban/board?board=default", |_| {
        (
            200,
            json!({
                "columns": [{"name": "todo", "tasks": []}],
                "tenants": [], "assignees": [], "latest_event_id": 1
            }),
        )
    });
    gateway.configure_rest_route("GET", "/api/plugins/kanban/workflow", |_| {
        (
            200,
            json!({
                "columns": [{"key": "todo", "label": "To do", "icon": "", "drag_target": true}],
                "manual": {}, "archived": "archived"
            }),
        )
    });
    let config = home.path().join(".talaria");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("config.toml"), "[ui]\nmouse = true\n").unwrap();
    let mut terminal = Launch::new(home.path())
        .args(&[
            "--no-ensure",
            "--profile",
            "fixture",
            "--provider",
            "opencode-go",
            "--model",
            "muse-spark-1.3-contributor",
            "--effort",
            "max",
        ])
        .size(28, 100)
        .answer_queries()
        .spawn();
    let limit = Duration::from_secs(5);
    assert!(terminal.wait_for_text(COMPOSER_ROW, limit));
    type_line(&mut terminal, "/kanban");
    let click = |terminal: &mut Terminal, label: &str| {
        assert!(
            terminal.wait_for_text(label, limit),
            "{}",
            terminal.screen_text()
        );
        let screen = terminal.screen_text();
        let (y, prefix) = screen
            .lines()
            .enumerate()
            .find_map(|(y, line)| line.split_once(label).map(|(prefix, _)| (y + 1, prefix)))
            .unwrap();
        let x = prefix.width() + 1;
        terminal.type_keys(&format!("\x1b[<0;{x};{y}M\x1b[<0;{x};{y}m"));
    };
    click(&mut terminal, "/ filter");
    assert!(terminal.wait_for_text("Filter:", limit));
    terminal.type_keys("needle");
    assert!(terminal.wait_for_text("Filter: needle", limit));
    click(&mut terminal, "Esc cancel");
    click(&mut terminal, "Esc close");
    assert!(terminal.wait_for_text(COMPOSER_ROW, limit));
}
