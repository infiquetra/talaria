//! The screenshot tool, run as a program.
//!
//! Most tests here give it stand-ins for `talaria` and for the gateway double: two small
//! shell scripts. That keeps them quick and lets a test decide exactly what is on the
//! screen and when. The last tests read the scenes and images kept in the repository.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SCENES: [(&str, &str); 3] = [
    ("answer-and-diff", "tool-diff.jsonl"),
    ("approval", "approval.jsonl"),
    ("subagents", "subagent-batch.jsonl"),
];

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A folder with one scene, one recording by name, and the two stand-in programs.
struct Bench {
    root: tempfile::TempDir,
}

impl Bench {
    /// `program` is the body of the stand-in for `talaria`; `steps` are the scene's steps.
    fn new(program: &str, steps: &str) -> Self {
        let root = tempfile::tempdir().expect("temporary folder");
        let path = root.path();
        std::fs::create_dir_all(path.join("scenes")).expect("scenes");
        std::fs::create_dir_all(path.join("fixtures")).expect("fixtures");
        std::fs::write(path.join("fixtures/turn.jsonl"), "").expect("recording");
        std::fs::write(
            path.join("scenes/greeting.toml"),
            format!("fixture = \"turn.jsonl\"\ncols = 60\nrows = 10\n{steps}"),
        )
        .expect("scene");
        // The stand-in for the gateway double prints an address and stays up, as the double
        // does. Nothing connects to it.
        script(
            &path.join("gateway"),
            "echo http://127.0.0.1:9/\nexec tail -f /dev/null\n",
        );
        script(&path.join("talaria"), program);
        Self { root }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn run(&self, out: &str, extra: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_talaria-demo"))
            .arg("--scenes")
            .arg(self.path("scenes"))
            .arg("--fixtures")
            .arg(self.path("fixtures"))
            .arg("--talaria")
            .arg(self.path("talaria"))
            .arg("--gateway")
            .arg(self.path("gateway"))
            .arg("--out")
            .arg(self.path(out))
            .args(extra)
            .output()
            .expect("the tool runs")
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
    }
}

fn script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}")).expect("script");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("mode");
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A program that asks for a name, greets it, and then stays on the screen.
const GREETER: &str = "printf 'name?\\r\\n'\nIFS= read -r name\nprintf 'hello %s, ready\\r\\n' \"$name\"\nIFS= read -r rest\n";
const GREETER_STEPS: &str = "
[[step]]
expect = [\"name?\"]
type = \"Ada\"
press = [\"enter\"]

[[step]]
expect = [\"hello Ada, ready\"]
";

#[test]
fn a_scene_is_drawn_from_the_screen_its_steps_reach() {
    let bench = Bench::new(GREETER, GREETER_STEPS);
    let output = bench.run("out", &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    let image = bench.read("out/greeting.svg");
    assert!(image.contains(">name?</text>"), "{image}");
    assert!(image.contains(">hello Ada, ready</text>"), "{image}");
    // One screen for each step, then the line that holds the last one.
    let cast = bench.read("out/greeting.cast");
    let lines: Vec<&str> = cast.lines().collect();
    assert_eq!(lines.len(), 4, "{cast}");
    assert_eq!(lines[0], r#"{"version": 2, "width": 60, "height": 10}"#);
    assert!(lines[1].contains("name?") && !lines[1].contains("hello"));
    assert!(lines[2].contains("hello Ada, ready"));
}

#[test]
fn binaries_may_be_named_from_the_folder_the_tool_is_run_in() {
    // As the build does: `--talaria target/debug/talaria`. The program is started in a
    // temporary home of its own, so its name must not be read from there.
    let bench = Bench::new(GREETER, GREETER_STEPS);
    std::fs::create_dir_all(bench.path("built/debug")).expect("folder");
    for name in ["talaria", "gateway"] {
        std::fs::copy(bench.path(name), bench.path(&format!("built/debug/{name}"))).expect("copy");
    }
    let output = Command::new(env!("CARGO_BIN_EXE_talaria-demo"))
        .current_dir(bench.path(""))
        .args([
            "--scenes",
            "scenes",
            "--fixtures",
            "fixtures",
            "--out",
            "out",
        ])
        .args(["--talaria", "built/debug/talaria"])
        .args(["--gateway", "built/debug/gateway"])
        .output()
        .expect("the tool runs");
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        bench
            .read("out/greeting.svg")
            .contains(">hello Ada, ready</text>")
    );

    // A program that is not there is named as it was given, before any scene is run, and
    // the error says nothing of the temporary home it would have been started in.
    for (talaria, gateway, named) in [
        (
            "built/debug/missing",
            "built/debug/gateway",
            "built/debug/missing",
        ),
        ("built/debug/talaria", "built/debug", "built/debug"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_talaria-demo"))
            .current_dir(bench.path(""))
            .args([
                "--scenes",
                "scenes",
                "--fixtures",
                "fixtures",
                "--out",
                "none",
            ])
            .args(["--talaria", talaria, "--gateway", gateway])
            .output()
            .expect("the tool runs");
        assert_eq!(output.status.code(), Some(1));
        let said = stderr(&output);
        assert_eq!(
            said.trim_end(),
            format!("talaria-demo: {named} is not a program file")
        );
        assert!(!bench.path("none").exists());
    }
}

#[test]
fn a_step_waits_for_its_text_however_late_it_comes() {
    // The marker is printed more than a second after the keys arrive. A capture taken at a
    // fixed moment would miss it; one taken when the marker is on the screen cannot.
    let slow = GREETER.replace("printf 'hello", "sleep 1.2\nprintf 'hello");
    let bench = Bench::new(&slow, GREETER_STEPS);
    let output = bench.run("out", &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        bench
            .read("out/greeting.svg")
            .contains(">hello Ada, ready</text>")
    );
}

#[test]
fn a_step_whose_text_never_comes_fails_and_names_the_scene() {
    let steps = GREETER_STEPS.replace("hello Ada, ready", "goodbye Ada");
    let bench = Bench::new(GREETER, &steps);
    let output = bench.run("out", &["--step-limit-ms", "600"]);
    assert_eq!(output.status.code(), Some(1));
    let said = stderr(&output);
    assert!(said.contains("scene greeting: step 2"), "{said}");
    assert!(said.contains("never showed expected text 1 of 1"), "{said}");
    // Nothing that was on the screen is repeated: it has not been searched for private
    // text, and the error may be read by others. Nothing is written.
    for shown in ["hello", "Ada", "ready", "name?"] {
        assert!(!said.contains(shown), "the error repeats {shown}: {said}");
    }
    assert_eq!(said.lines().count(), 1, "{said}");
    assert!(!bench.path("out/greeting.svg").exists());
    assert!(!bench.path("out/greeting.cast").exists());
}

#[test]
fn a_program_that_exits_early_fails_at_once() {
    let bench = Bench::new("printf 'name?\\r\\n'\n", GREETER_STEPS);
    let started = std::time::Instant::now();
    let output = bench.run("out", &[]);
    assert_eq!(output.status.code(), Some(1));
    let said = stderr(&output);
    assert!(said.contains("scene greeting: step "), "{said}");
    assert!(said.contains("the program exited"), "{said}");
    assert!(
        !said.contains("name?"),
        "the error repeats the screen: {said}"
    );
    // It does not wait out the twenty seconds a step may take.
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

#[test]
fn a_capture_that_keeps_coming_too_late_fails_after_three_tries() {
    let steps = format!("{GREETER_STEPS}late = [\"ready\"]\n");
    let bench = Bench::new(GREETER, &steps);
    let output = bench.run("out", &[]);
    assert_eq!(output.status.code(), Some(1));
    let said = stderr(&output);
    assert!(said.contains("scene greeting: step 2"), "{said}");
    assert!(
        said.contains("too late: late text 1 of 1 was showing, in each of 3 tries"),
        "{said}"
    );
    assert!(
        !said.contains("Ada"),
        "the error repeats the screen: {said}"
    );
    assert!(!bench.path("out/greeting.svg").exists());
}

/// The greeter, also printing `shown` (a shell word) on a line of its own.
fn greeter_showing(shown: &str) -> String {
    GREETER.replace(
        "ready\\r\\n' \"$name\"",
        &format!("ready\\r\\n%s\\r\\n' \"$name\" {shown}"),
    )
}

#[test]
fn private_text_on_the_screen_fails_the_render() {
    // The stand-in shows where its home folder is, as a careless status line might, or an
    // answer quotes a header, a path or a link.
    for (shown, kind) in [
        ("\"$HOME\"", "a local path"),
        ("/Users/someone/notes.txt", "a home folder path"),
        ("/home/someone/notes.txt", "a home folder path"),
        ("/root/.ssh/id_ed25519", "a home folder path"),
        ("/tmp/build/notes.txt", "a temporary path"),
        ("file:///srv/notes.txt", "a link to a local file"),
        ("'Authorization: Bearer abc123def456'", "a sign-in header"),
        ("'bearer abc123def456'", "a sign-in header"),
        ("'your token is abc123'", "a word for a secret"),
        ("http://127.0.0.1:8642", "a loopback address"),
        ("SENTINEL-access", "a sign-in token"),
        ("2026-10-24", "a date"),
        ("03:44:05", "a time of day"),
    ] {
        let bench = Bench::new(&greeter_showing(shown), GREETER_STEPS);
        let output = bench.run("out", &[]);
        assert_eq!(output.status.code(), Some(1), "{shown}");
        let said = stderr(&output);
        assert!(said.contains("scene greeting"), "{said}");
        assert!(said.contains("private or changing text"), "{said}");
        assert!(said.contains(kind), "{shown}: {said}");
        // Neither file is written, not even the one drawn first.
        assert!(!bench.path("out").exists(), "{shown}");
        // The error says what kind of text was found and repeats none of it: not the
        // text, not the rest of the screen, and not the temporary home it ran in.
        let rejected = shown.trim_matches(['\'', '"']);
        for text in [
            rejected,
            "abc123",
            "someone",
            "hello",
            "Ada",
            "talaria-demo-",
            "/var/",
            "/tmp/",
        ] {
            assert!(!said.contains(text), "the error repeats {text}: {said}");
        }
        assert_eq!(said.lines().count(), 1, "{said}");
    }
}

#[test]
fn checking_the_kept_files_searches_the_screen_too() {
    let shown = "'Authorization: Bearer abc123def456'";
    let bench = Bench::new(&greeter_showing(shown), GREETER_STEPS);
    let output = bench.run("out", &["--check"]);
    assert_eq!(output.status.code(), Some(1));
    let said = stderr(&output);
    assert!(said.contains("scene greeting"), "{said}");
    assert!(said.contains("a sign-in header"), "{said}");
    assert!(
        !said.contains("abc123") && !said.contains("Bearer"),
        "{said}"
    );
    assert!(!bench.path("out").exists());
}

#[test]
fn one_scene_with_private_text_stops_every_file_from_being_written() {
    // The first scene is clean. The second types a path, which the terminal echoes.
    let bench = Bench::new(GREETER, GREETER_STEPS);
    let clean = std::fs::read_to_string(bench.path("scenes/greeting.toml")).expect("scene");
    std::fs::write(
        bench.path("scenes/second.toml"),
        clean.replace("Ada", "/root/.ssh/id_ed25519"),
    )
    .expect("scene");
    let output = bench.run("out", &[]);
    assert_eq!(output.status.code(), Some(1));
    let said = stderr(&output);
    assert!(said.contains("scene second: step "), "{said}");
    assert!(said.contains("a home folder path"), "{said}");
    assert!(!said.contains("/root"), "{said}");
    assert!(
        !bench.path("out").exists(),
        "a file was written before the failure"
    );

    // Alone, the clean scene is written.
    assert!(bench.run("out", &["--scene", "greeting"]).status.success());
    assert!(bench.path("out/greeting.svg").exists());
}

#[test]
fn two_runs_write_the_same_bytes_and_check_compares_them() {
    let bench = Bench::new(GREETER, GREETER_STEPS);
    assert!(bench.run("first", &[]).status.success());
    assert!(bench.run("second", &[]).status.success());
    for name in ["greeting.svg", "greeting.cast"] {
        assert_eq!(
            bench.read(&format!("first/{name}")),
            bench.read(&format!("second/{name}")),
            "{name}"
        );
    }

    let same = bench.run("first", &["--check"]);
    assert!(same.status.success(), "{}", stderr(&same));
    let listed = String::from_utf8_lossy(&same.stdout).into_owned();
    assert_eq!(listed.matches("same ").count(), 2, "{listed}");

    // A file that no longer matches the screen is named, and it is left as it was.
    let stale = bench
        .read("first/greeting.svg")
        .replace("hello Ada", "hello Bob");
    std::fs::write(bench.path("first/greeting.svg"), &stale).expect("edit");
    let differs = bench.run("first", &["--check"]);
    assert_eq!(differs.status.code(), Some(1));
    let listed = String::from_utf8_lossy(&differs.stdout).into_owned();
    assert!(
        listed.contains("differs") && listed.contains("greeting.svg"),
        "{listed}"
    );
    assert!(stderr(&differs).contains("without --check"));
    assert_eq!(bench.read("first/greeting.svg"), stale);

    // A file that is not there differs too.
    let missing = bench.run("nowhere", &["--check"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(!bench.path("nowhere").exists());
}

#[test]
fn a_scene_may_only_name_a_recording_in_the_fixtures_folder() {
    let bench = Bench::new(GREETER, GREETER_STEPS);
    let scene = bench.path("scenes/greeting.toml");
    let text = std::fs::read_to_string(&scene).expect("scene");
    for fixture in ["../fixtures/turn.jsonl", "missing.jsonl"] {
        std::fs::write(&scene, text.replace("turn.jsonl", fixture)).expect("scene");
        let output = bench.run("out", &[]);
        assert_eq!(output.status.code(), Some(1), "{fixture}");
        assert!(
            stderr(&output).contains("scene greeting"),
            "{}",
            stderr(&output)
        );
        assert!(!bench.path("out").exists(), "{fixture}");
    }
}

#[test]
fn a_recording_reached_through_a_link_is_refused() {
    let bench = Bench::new(GREETER, GREETER_STEPS);
    let scene = bench.path("scenes/greeting.toml");
    let text = std::fs::read_to_string(&scene).expect("scene");
    // A copy of a recording kept somewhere else, and links to it and to the real one.
    std::fs::write(bench.path("elsewhere.jsonl"), "").expect("copy");
    std::os::unix::fs::symlink(
        bench.path("elsewhere.jsonl"),
        bench.path("fixtures/out.jsonl"),
    )
    .expect("link");
    std::os::unix::fs::symlink(
        bench.path("fixtures/turn.jsonl"),
        bench.path("fixtures/in.jsonl"),
    )
    .expect("link");
    for fixture in ["out.jsonl", "in.jsonl"] {
        std::fs::write(&scene, text.replace("turn.jsonl", fixture)).expect("scene");
        for extra in [&[][..], &["--check"][..], &["--list"][..]] {
            let output = bench.run("out", extra);
            assert_eq!(output.status.code(), Some(1), "{fixture} {extra:?}");
            let said = stderr(&output);
            assert!(said.contains("scene greeting"), "{said}");
            assert!(said.contains("is a link"), "{said}");
            assert!(!said.contains("elsewhere"), "{said}");
            assert!(!bench.path("out").exists(), "{fixture}");
        }
    }
    // A fixtures folder that is itself a link is followed: the recording is a file of its
    // own inside the folder the link names.
    std::fs::write(&scene, &text).expect("scene");
    std::os::unix::fs::symlink(bench.path("fixtures"), bench.path("linked")).expect("link");
    let output = Command::new(env!("CARGO_BIN_EXE_talaria-demo"))
        .arg("--scenes")
        .arg(bench.path("scenes"))
        .arg("--fixtures")
        .arg(bench.path("linked"))
        .arg("--list")
        .output()
        .expect("the tool runs");
    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn the_kept_scenes_each_play_a_recording_from_the_fixtures_folder() {
    let output = Command::new(env!("CARGO_BIN_EXE_talaria-demo"))
        .arg("--list")
        .output()
        .expect("the tool runs");
    assert!(output.status.success(), "{}", stderr(&output));
    let listed = String::from_utf8_lossy(&output.stdout).into_owned();
    let expected: String = SCENES
        .iter()
        .map(|(scene, fixture)| format!("{scene}\t{fixture}\n"))
        .collect();
    assert_eq!(listed, expected);
    for (_, fixture) in SCENES {
        assert!(repository().join("fixtures/frames").join(fixture).is_file());
    }
}

#[test]
fn the_kept_scenes_never_wait_a_fixed_time() {
    // A scene file has no way to ask for a pause: an unknown key is an error.
    let bench = Bench::new(GREETER, &format!("{GREETER_STEPS}sleep_ms = 500\n"));
    let output = bench.run("out", &[]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("sleep_ms"), "{}", stderr(&output));
    for (scene, _) in SCENES {
        let path = repository().join(format!("tools/demo/scenes/{scene}.toml"));
        let text = std::fs::read_to_string(&path).expect("scene");
        assert!(text.contains("expect = ["), "{scene}");
        for word in ["sleep", "wait", "delay", "pause"] {
            assert!(!text.contains(&format!("{word} =")), "{scene}: {word}");
        }
    }
}

/// Whether `word` is in `text` with no letter or digit against either end of it.
fn has_word(text: &str, word: &str) -> bool {
    let joined = |neighbour: Option<char>| neighbour.is_some_and(char::is_alphanumeric);
    text.match_indices(word).any(|(start, _)| {
        !joined(text[..start].chars().next_back())
            && !joined(text[start + word.len()..].chars().next())
    })
}

/// Whether `text` holds the shape somewhere: `d` is any digit, anything else is itself.
fn has_shape(text: &str, shape: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let shape: Vec<char> = shape.chars().collect();
    chars.windows(shape.len()).any(|window| {
        window.iter().zip(&shape).all(|(ch, want)| match want {
            'd' => ch.is_ascii_digit(),
            want => ch == want,
        })
    })
}

#[test]
fn the_kept_images_hold_no_private_or_changing_text() {
    let mut names: Vec<String> = Vec::new();
    for key in ["USER", "LOGNAME"] {
        names.extend(std::env::var(key).ok());
    }
    if let Ok(host) = Command::new("hostname").output() {
        let host = String::from_utf8_lossy(&host.stdout).trim().to_string();
        names.extend(host.split('.').next().map(str::to_string));
        names.push(host);
    }
    names.retain(|name| name.len() >= 3);
    let home = std::env::var("HOME").unwrap_or_default();

    for (scene, _) in SCENES {
        for extension in ["svg", "cast"] {
            let file = format!("docs/images/{scene}.{extension}");
            let text = std::fs::read_to_string(repository().join(&file))
                .unwrap_or_else(|error| panic!("{file}: {error}"));
            for path in [
                "/Users/",
                "/home/",
                "/tmp/",
                "/private/",
                "/var/folders/",
                "/root",
                "file://",
            ] {
                assert!(!text.contains(path), "{file} holds the path {path}");
            }
            assert!(
                home.len() < 2 || !text.contains(&home),
                "{file} holds the home folder"
            );
            for address in ["127.0.0.1", "localhost", "[::1]"] {
                assert!(
                    !text.contains(address),
                    "{file} holds the address {address}"
                );
            }
            assert!(!text.contains("SENTINEL-"), "{file} holds a sign-in token");
            // Whatever the letter case, as the tool searches before it writes.
            let lower = text.to_lowercase();
            for secret in [
                "authorization",
                "bearer ",
                "cookie:",
                "token",
                "ticket",
                "password",
                "passwd",
                "secret",
                "api_key",
                "api-key",
                "apikey",
            ] {
                assert!(!lower.contains(secret), "{file} holds {secret}");
            }
            for name in &names {
                assert!(!has_word(&text, name), "{file} holds a local name");
            }
            assert!(!has_shape(&text, "dddd-dd-dd"), "{file} holds a date");
            assert!(!has_shape(&text, "dd:dd:dd"), "{file} holds a time of day");
            assert!(!text.contains("timestamp"), "{file} holds a timestamp");
            assert!(!text.contains("pid"), "{file} holds a process id");
        }
    }
}

#[test]
fn the_kept_images_stand_on_their_own_on_a_light_or_a_dark_page() {
    let shows = [
        (
            "answer-and-diff",
            vec![">Edit</text>", ">+ gamma</text>", ">done</text>"],
        ),
        (
            "approval",
            vec!["Approval needed", "1. Allow once", "needs you"],
        ),
        (
            "subagents",
            vec![">Delegate</text>", "Subagents", "1 running"],
        ),
    ];
    for (scene, wanted) in shows {
        let file = format!("docs/images/{scene}.svg");
        let image = std::fs::read_to_string(repository().join(&file))
            .unwrap_or_else(|error| panic!("{file}: {error}"));
        let lines: Vec<&str> = image.lines().collect();
        // A size of its own, so it scales with the page.
        assert!(
            lines[0].starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 "),
            "{file}"
        );
        // Fonts by name, ending in whichever monospace font the reader has.
        assert!(lines[0].contains("font-family=\"ui-monospace, "), "{file}");
        assert!(lines[0].contains(", monospace\""), "{file}");
        // Its own background under everything else, and no colour left to the page.
        assert!(lines[2].starts_with("<rect width=\""), "{file}");
        assert!(lines[2].ends_with("fill=\"#0d1117\"/>"), "{file}");
        assert!(
            !image.contains("currentColor") && !image.contains("<style"),
            "{file}"
        );
        for line in lines.iter().filter(|line| line.starts_with("<text ")) {
            assert!(line.contains(" fill=\"#"), "{file}: {line}");
            assert!(line.contains(" textLength=\""), "{file}: {line}");
        }
        // Nothing is fetched or run when it is shown.
        for outside in ["href", "<script", "<image", "<foreignObject", "url("] {
            assert!(!image.contains(outside), "{file} holds {outside}");
        }
        for text in wanted {
            assert!(image.contains(text), "{file} does not show {text}");
        }

        let file = format!("docs/images/{scene}.cast");
        let cast = std::fs::read_to_string(repository().join(&file))
            .unwrap_or_else(|error| panic!("{file}: {error}"));
        let mut lines = cast.lines();
        assert_eq!(
            lines.next(),
            Some(r#"{"version": 2, "width": 100, "height": 30}"#),
            "{file}"
        );
        let mut last = -1.0;
        for line in lines {
            let event: serde_json::Value = serde_json::from_str(line).expect("an event");
            let time = event[0].as_f64().expect("a time");
            assert!(time > last && time.fract() == 0.0, "{file}: {time}");
            last = time;
            assert_eq!(event[1], "o", "{file}");
            assert!(event[2].is_string(), "{file}");
        }
        assert!(last >= 4.0, "{file}");
    }
}
