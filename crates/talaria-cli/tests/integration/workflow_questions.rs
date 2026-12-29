//! The commands that ask before they change a run show their question before they wait for the
//! answer.
#![cfg(unix)]

use crate::workflow_swarm_resume::{Place, Runner, SWARM, with_a_worker, with_a_worker_of};
use portable_pty::{PtySize, native_pty_system};
use serde_json::Value;
use std::{
    fs,
    io::{Read as _, Write as _},
    path::Path,
    process::Stdio,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

pub(crate) fn id(runner: &Runner) -> &str {
    runner.0.file_name().unwrap().to_str().unwrap()
}
pub(crate) fn board(folder: &Path, kind: &str) -> usize {
    let text = fs::read_to_string(folder.join("board.jsonl")).unwrap_or_default();
    let is_it = |line: &&str| {
        let line: Value = serde_json::from_str(line).unwrap();
        line["type"] == kind
    };
    text.lines().filter(is_it).count()
}

/// A command in a terminal, as a person sees it.
struct Terminal {
    seen: Arc<Mutex<Vec<u8>>>,
    keys: Box<dyn std::io::Write + Send>,
    child: std::process::Child,
    _pair: portable_pty::PtyPair,
}
impl Terminal {
    fn open(place: &Place, args: &[&str]) -> Self {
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
        let mut command = place.workflow(args);
        command.stdin(end()).stdout(end()).stderr(end());
        let child = command.spawn().unwrap();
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
            child,
            _pair: pair,
        }
    }
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.seen.lock().unwrap()).into_owned()
    }
    /// Wait until the terminal has this text.
    fn shows(&self, part: &str) -> bool {
        let until = Instant::now() + Duration::from_secs(20);
        while !self.text().contains(part) {
            if Instant::now() > until {
                return false;
            }
            thread::sleep(Duration::from_millis(20));
        }
        true
    }
    fn answers(mut self, answer: &str) -> (i32, String) {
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
        (status.code().unwrap(), self.text())
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// No to this command changes nothing, and yes adds one line of this kind to the board. The person
/// reads the question first each time.
pub(crate) fn asks_first(place: &Place, runner: &Runner, args: &[&str], kind: &str) {
    for (answer, code, lines) in [("n\n", 2, 0), ("y\n", 0, 1)] {
        let terminal = Terminal::open(place, args);
        assert!(
            terminal.shows("[y/N]"),
            "{kind}: the terminal has only {:?}",
            terminal.text()
        );
        let (ended, said) = terminal.answers(answer);
        assert_eq!(ended, code, "{said}");
        assert_eq!(board(&runner.0, kind), lines, "{said}");
    }
}

#[test]
fn the_question_of_a_raise_is_there_before_its_answer() {
    let place = Place::new();
    let (runner, _) = with_a_worker(&place);
    let args = ["raise", id(&runner), "--turns", "90"];
    asks_first(&place, &runner, &args, "raise");
}

#[test]
fn the_question_of_a_move_is_there_before_its_answer() {
    let place = Place::new();
    let two = SWARM.replace("[['cheap']]", "[['cheap'], ['strong']]");
    let (runner, _) = with_a_worker_of(&place, &two);
    let args = ["step", id(&runner), "layout", "2"];
    asks_first(&place, &runner, &args, "shift");
}
