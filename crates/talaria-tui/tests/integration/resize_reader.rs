//! A change of the window's size and a key that come in the same instant, on a real
//! pseudo-terminal. The test starts itself as the program in that terminal.

#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crossterm::event::{Event, KeyCode};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use talaria_tui::terminal::{InputThread, TerminalGuard, spawn_input, terminal_size};

const LIMIT: Duration = Duration::from_secs(20);
const CHILD: &str = "TALARIA_TEST_RESIZE_READER";

/// Wait until this holds. The program is alone in its terminal, so nothing else can end it.
fn until(what: &str, mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < LIMIT, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn key_is_there() -> bool {
    let stdin = std::io::stdin();
    let fd = stdin.as_fd();
    let mut fds = [PollFd::new(&fd, PollFlags::IN)];
    let now = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    matches!(poll(&mut fds, Some(&now)), Ok(1))
}

fn say(line: &str) {
    let mut out = std::io::stdout();
    write!(out, "{line}\r\n").expect("write");
    out.flush().expect("flush");
}

/// The program in the terminal. It lets a size change and a key pile up while the reader is
/// paused, which is what happens to a reader that is slow for a moment.
#[test]
#[ignore = "started by the other tests in a terminal of its own"]
fn reader() {
    let Ok(order) = std::env::var(CHILD) else {
        return;
    };
    let _guard = TerminalGuard::acquire().expect("raw mode");
    let (sender, events) = mpsc::channel();
    let input = spawn_input(move |event| sender.send(event).is_ok()).expect("a terminal");
    say("READY");
    // The first key shows that the reader listens, and with it the signal handler is there.
    let first = events.recv_timeout(LIMIT).expect("the first key");
    assert!(matches!(first, Event::Key(key) if key.code == KeyCode::Char('a')));
    if order == "idle" {
        say(&format!("CPU {}", idle_micros()));
        std::process::exit(0);
    }
    if order == "burst" {
        burst(&input, &events);
    }
    for round in 0..5_u16 {
        input.pause().expect("pause");
        let before = terminal_size().expect("size");
        let resized = || terminal_size().is_ok_and(|size| size != before);
        say(&format!("PAUSED {round}"));
        if order == "key-first" {
            until("the key", key_is_there);
            say("NEXT");
            until("the size", resized);
        } else {
            until("the size", resized);
            say("NEXT");
            until("the key", key_is_there);
        }
        let size = terminal_size().expect("size");
        input.resume();
        // Nothing else is typed until both are here.
        let (mut keys, mut sizes) = (0, Vec::new());
        while keys == 0 || sizes.is_empty() {
            match events.recv_timeout(LIMIT) {
                Ok(Event::Key(_)) => keys += 1,
                Ok(Event::Resize(cols, rows)) => sizes.push((cols, rows)),
                Ok(_) => {}
                Err(_) => {
                    say(&format!(
                        "LOST {order} round {round}: {keys} keys, sizes {sizes:?}"
                    ));
                    std::process::exit(3);
                }
            }
        }
        // One more key goes the whole way, so a second event for the same size is here by now.
        say("AGAIN");
        while let Ok(event) = events.recv_timeout(LIMIT) {
            match event {
                Event::Resize(cols, rows) => sizes.push((cols, rows)),
                Event::Key(_) => break,
                _ => {}
            }
        }
        say(&format!("ROUND {round} {sizes:?} of {size:?}"));
        assert_eq!(sizes, [size]);
    }
    say("DONE");
    std::process::exit(0);
}

/// The processor time of the quietest of some seconds in which nothing happens.
fn idle_micros() -> i64 {
    let used = || {
        let now = rustix::time::clock_gettime(rustix::time::ClockId::ProcessCPUTime);
        now.tv_sec * 1_000_000 + now.tv_nsec / 1_000
    };
    let second = |_| {
        let before = used();
        std::thread::sleep(Duration::from_secs(1));
        used() - before
    };
    (0..4).map(second).min().expect("some seconds")
}

/// Several keys come with one read. All of them are here before anything else is typed, and so
/// is a new size that the terminal had meanwhile.
fn burst(input: &InputThread, events: &mpsc::Receiver<Event>) -> ! {
    for _ in 0..20 {
        input.pause().expect("pause");
        say("BURST");
        until("the keys", key_is_there);
        input.resume();
        let mut got = String::new();
        while got.len() < 6 {
            match events.recv_timeout(LIMIT) {
                Ok(Event::Key(key)) => got.extend(key.code.as_char()),
                Ok(_) => {}
                Err(_) => {
                    say(&format!("LOST after {got:?}"));
                    std::process::exit(3);
                }
            }
        }
        assert_eq!(got, "bcdefg");
    }
    say("DONE");
    std::process::exit(0)
}

fn resize(master: &dyn MasterPty, cols: u16, rows: u16) {
    let size = PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    };
    master.resize(size).expect("resize");
}

fn drive(order: &str) -> String {
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .expect("a pseudo-terminal");
    let mut command = CommandBuilder::new(std::env::current_exe().expect("test binary"));
    for arg in [
        "resize_reader::reader",
        "--exact",
        "--ignored",
        "--nocapture",
    ] {
        command.arg(arg);
    }
    command.env(CHILD, order);
    let mut child = pair.slave.spawn_command(command).expect("the reader");
    drop(pair.slave);
    let mut keys = pair.master.take_writer().expect("writer");
    let mut lines = BufReader::new(pair.master.try_clone_reader().expect("reader"));
    let mut seen = String::new();
    let mut width = 80;
    let mut key = |byte: &[u8]| {
        keys.write_all(byte).expect("type");
        keys.flush().expect("flush");
    };
    loop {
        let mut line = String::new();
        match lines.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        seen.push_str(&line);
        let line = line.trim();
        let is_size_first = order == "size-first";
        if line.contains("READY") {
            key(b"a");
        } else if line == "BURST" {
            key(b"bcdefg");
        } else if line.starts_with("PAUSED") {
            width += 1;
            if is_size_first {
                resize(&*pair.master, width, 30);
            } else {
                key(b"b");
            }
        } else if line == "NEXT" {
            if is_size_first {
                key(b"b");
            } else {
                resize(&*pair.master, width, 30);
            }
        } else if line == "AGAIN" {
            key(b"c");
        } else if line == "DONE" || line.starts_with("CPU ") {
            break;
        }
    }
    let status = child.wait().expect("the reader ends");
    let is_done = seen.contains("DONE") || seen.contains("CPU ");
    assert!(is_done && status.success(), "{order}:\n{seen}");
    seen
}

/// The reader looks forty times a second. It must not go round and round between two looks.
#[test]
fn a_reader_that_nobody_types_for_uses_almost_no_processor_time() {
    let seen = drive("idle");
    let (_, micros) = seen.rsplit_once("CPU ").expect("a number");
    let micros: u64 = micros.trim().parse().expect("a number");
    assert!(micros < 10_000, "{micros} microseconds in a second");
}

#[test]
fn keys_that_come_with_one_read_do_not_wait_for_the_next_key() {
    drive("burst");
}

#[test]
fn a_size_that_changes_together_with_a_key_is_never_missed() {
    drive("key-first");
}

#[test]
fn a_key_that_comes_together_with_a_new_size_does_not_wait_for_the_next_key() {
    drive("size-first");
}
