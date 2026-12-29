//! The workspace inside Zellij, in a session that no person has.
//!
//! Zellij gets a configuration, a layout, a cache and a socket folder of its own and draws for
//! nobody: the session starts in the background, and the test reads the screen from Zellij.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const LINES: usize = 200;
/// How long the test waits for something to happen before it gives up.
const PATIENCE: Duration = Duration::from_secs(90);
/// The socket folder has the name of this run in it, so the server is easy to tell from others.
/// It is named from the folder of the test, because the path of a socket has to be short.
const SESSION: &str = "workspace";

struct Zellij {
    program: PathBuf,
    folder: tempfile::TempDir,
    sockets: String,
}

impl Zellij {
    fn start(program: PathBuf) -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        for name in ["home", "config", "config/layouts", "cache", "tmp"] {
            std::fs::create_dir(folder.path().join(name)).expect("a folder");
        }
        let write = |name: &str, text: &str| {
            std::fs::write(folder.path().join(name), text).expect("a file");
        };
        write(
            "config/config.kdl",
            "default_layout \"plain\"\nshow_startup_tips false\nshow_release_notes false\n\
             session_serialization false\nscroll_buffer_size 5000\n",
        );
        write("config/layouts/plain.kdl", "layout {\n    pane\n}\n");
        let sockets = format!("s{}", std::process::id());
        std::fs::create_dir(folder.path().join(&sockets)).expect("a folder");
        let zellij = Self {
            program,
            folder,
            sockets,
        };
        let shell = ["--", "bash", "--noprofile", "--norc"];
        zellij.run(&[&["attach", "--create-background", SESSION][..], &shell].concat());
        zellij
    }

    fn path(&self) -> &Path {
        self.folder.path()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.program);
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("LANG", "C.UTF-8")
            .env("TERM", "xterm-256color")
            .env("SHELL", "/bin/sh")
            .env("PS1", "ready> ")
            .env("HOME", self.path().join("home"))
            .env("TMPDIR", self.path().join("tmp"))
            .env("XDG_CACHE_HOME", self.path().join("cache"))
            .env("ZELLIJ_CONFIG_DIR", self.path().join("config"))
            .env("ZELLIJ_SOCKET_DIR", &self.sockets)
            .current_dir(self.path())
            .args(args)
            .stdin(Stdio::null());
        command
    }

    fn output(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("zellij runs")
    }

    fn run(&self, args: &[&str]) -> String {
        let output = self.output(args);
        assert!(
            output.status.success(),
            "zellij {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("text")
    }

    fn action(&self, args: &[&str]) -> String {
        self.run(&[&["--session", SESSION, "action"][..], args].concat())
    }

    /// The screen of the first pane, with everything above it.
    fn screen(&self) -> String {
        self.action(&["dump-screen", "--pane-id", "terminal_0", "--full"])
    }

    fn send(&self, text: &str) {
        self.action(&["write-chars", "--pane-id", "terminal_0", text]);
    }

    /// The columns of the first pane.
    fn columns(&self) -> u64 {
        let list = self.action(&["list-panes", "--json", "--all"]);
        let panes: Vec<serde_json::Value> = serde_json::from_str(&list).expect("a list");
        let pane = panes
            .iter()
            .find(|pane| pane["id"] == 0 && pane["is_plugin"] == false)
            .expect("the pane");
        pane["pane_columns"].as_u64().expect("a width")
    }

    fn wait(&self, what: &str, mut happened: impl FnMut() -> bool) {
        let start = Instant::now();
        while !happened() {
            assert!(
                start.elapsed() < PATIENCE,
                "{what} did not happen:\n{}",
                self.screen()
            );
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn wait_for(&self, text: &str) {
        self.wait(text, || self.screen().contains(text));
    }

    /// The programs of this session that still run.
    fn running(&self) -> Vec<String> {
        let output = Command::new("ps")
            .args(["-A", "-o", "args="])
            .output()
            .expect("ps");
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter(|line| {
                line.contains(&format!("{}/", self.sockets)) || line.contains("./workspace_demo")
            })
            .map(str::to_owned)
            .collect()
    }

    fn end(&self) {
        let _ = self.output(&["kill-session", SESSION]);
    }
}

impl Drop for Zellij {
    fn drop(&mut self) {
        self.end();
    }
}

fn installed() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|folder| folder.join("zellij"))
        .find(|program| program.is_file())
}

#[test]
#[ignore = "needs Zellij and builds the workspace_demo example"]
fn workspace_in_zellij_survives_resizes_and_returns_every_line_once() {
    // A test cannot say at run time that it was skipped, and it must not count as passed.
    let Some(program) = installed() else {
        panic!("skipped: there is no zellij in PATH, so nothing was tested");
    };
    let target = PathBuf::from(
        std::env::var_os("CARGO_TARGET_DIR").expect("shared CARGO_TARGET_DIR required"),
    );
    assert!(
        crate::nested_cargo::cargo()
            .args(["build", "--workspace", "--example", "workspace_demo"])
            .status()
            .unwrap()
            .success()
    );
    let zellij = Zellij::start(program);
    std::os::unix::fs::symlink(
        target.join("debug/examples/workspace_demo"),
        zellij.path().join("workspace_demo"),
    )
    .expect("a link");

    zellij.wait_for("ready>");
    zellij.send("echo before the start\r");
    zellij.wait_for("\nbefore the start");
    let width = zellij.columns();
    zellij.send(&format!(
        "./workspace_demo --lines {LINES} --interval-ms 20 --workspace --answers answers; echo end-$?\r"
    ));
    zellij.wait_for("line 0020");

    // Another pane opens beside the workspace and closes again, twice.
    for _ in 0..2 {
        let other = zellij.action(&[
            "new-pane",
            "--no-focus",
            "--direction",
            "right",
            "--",
            "sleep",
            "600",
        ]);
        zellij.wait("a narrower pane", || zellij.columns() < width);
        let shown = last_line(&zellij.screen());
        zellij.wait("a new line in the narrow pane", || {
            let now = last_line(&zellij.screen());
            now > shown || now == LINES
        });
        zellij.action(&["close-pane", "--pane-id", other.trim()]);
        zellij.wait("the old width", || zellij.columns() == width);
    }
    zellij.wait_for(&format!("line {LINES:04}"));
    assert!(
        !zellij.screen().contains("before the start"),
        "the workspace has a screen of its own"
    );
    zellij.send("i");
    zellij.wait_for("before the start");
    zellij.send("q");
    zellij.wait_for("\nend-0");
    // The keyboard is the shell's again.
    zellij.send("echo after the end\r");
    zellij.wait_for("\nafter the end");

    let screen = zellij.screen();
    let rows: Vec<&str> = screen.lines().map(str::trim_end).collect();
    let lines: Vec<&str> = rows
        .iter()
        .copied()
        .filter(|row| row.starts_with("line "))
        .collect();
    let expected: Vec<String> = (1..=LINES).map(|n| format!("line {n:04}")).collect();
    assert_eq!(lines, expected, "{screen}");
    let at = |text: &str| rows.iter().position(|row| *row == text);
    assert!(at("before the start") < at("line 0001"), "{screen}");
    assert!(at("line 0200") < at("end-0"), "{screen}");
    assert!(at("end-0") < at("after the end"), "{screen}");
    assert_eq!(rows.iter().rfind(|row| !row.is_empty()), Some(&"ready>"));
    for left in ["\u{1b}", "^[", "[?", "2026", "7501", "rgb:", "w workspace"] {
        assert!(!screen.contains(left), "{left:?} is left over:\n{screen}");
    }

    // Written down for the person who reads this run. The cursor is known only when the last
    // question was answered, so nothing waited for the ones that Zellij leaves open.
    let answers = std::fs::read_to_string(zellij.path().join("answers")).expect("the answers");
    let version = zellij.run(&["--version"]);
    println!("{} answers the start questions:\n{answers}", version.trim());
    assert!(!answers.contains("cursor: None"), "{answers}");
    for known in ["keyboard", "sync"] {
        assert!(
            answers
                .lines()
                .any(|line| line.contains(known) && line.contains("true")),
            "{known}: {answers}"
        );
    }

    assert!(!zellij.running().is_empty(), "ps shows the server");
    zellij.end();
    let start = Instant::now();
    while !zellij.running().is_empty() {
        assert!(start.elapsed() < PATIENCE, "{:?}", zellij.running());
        thread::sleep(Duration::from_millis(50));
    }
}

fn last_line(screen: &str) -> usize {
    screen
        .lines()
        .filter_map(|row| row.split("line ").nth(1)?.get(..4)?.parse().ok())
        .max()
        .unwrap_or(0)
}
