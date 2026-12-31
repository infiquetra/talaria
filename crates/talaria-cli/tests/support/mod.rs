//! Process helpers for the binary tests. A child that does not exit is killed, and so is
//! anything it started.

#![allow(dead_code)]

use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once};
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, SlavePty, native_pty_system};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

/// The start of the binary's start-up query: the cursor position request.
const QUERY_MARK: &[u8] = b"\x1b[6n";

/// The marks around one redraw when the terminal supports synchronized output.
const SYNC_BEGIN: &[u8] = b"\x1b[?2026h";
const SYNC_END: &[u8] = b"\x1b[?2026l";

/// Output that is not on the screen yet. A redraw can reach the reader in several pieces, and
/// a terminal with synchronized output shows none of it until its end mark. Without this a
/// test can read a screen that has the new text but not yet its colours or its other half.
#[derive(Default)]
struct Unshown(Vec<u8>);

impl Unshown {
    /// Take more output and return what the terminal shows now, in order.
    fn shown_after(&mut self, output: &[u8]) -> Vec<u8> {
        self.0.extend_from_slice(output);
        let find = |from: usize, mark: &[u8]| {
            self.0[from..]
                .windows(mark.len())
                .position(|window| window == mark)
                .map(|at| from + at)
        };
        let mut from = 0;
        let shown = loop {
            let Some(begin) = find(from, SYNC_BEGIN) else {
                // The last bytes may be the first part of a begin mark.
                let cut = (1..SYNC_BEGIN.len())
                    .rev()
                    .find(|&len| self.0[from..].ends_with(&SYNC_BEGIN[..len]));
                break self.0.len() - cut.unwrap_or(0);
            };
            let Some(end) = find(begin, SYNC_END) else {
                break begin;
            };
            from = end + SYNC_END.len();
        };
        self.0.drain(..shown).collect()
    }
}

fn search_path(prefix: Option<&Path>) -> String {
    match prefix {
        Some(dir) => format!("{}:/usr/bin:/bin", dir.display()),
        None => "/usr/bin:/bin".to_string(),
    }
}

/// Where a child started with an emptied environment should write its coverage profile: this
/// process's own `LLVM_PROFILE_FILE`, made absolute. `None` when this run collects no coverage.
///
/// A child that is not told falls back to LLVM's default file name in whatever directory it
/// starts in, and a relative pattern would follow the child into its own working directory.
pub fn coverage_profile() -> Option<PathBuf> {
    absolute_profile(
        std::env::var_os("LLVM_PROFILE_FILE"),
        std::env::current_dir().ok(),
    )
}

fn absolute_profile(inherited: Option<OsString>, cwd: Option<PathBuf>) -> Option<PathBuf> {
    let pattern = PathBuf::from(inherited.filter(|value| !value.is_empty())?);
    if pattern.is_absolute() {
        return Some(pattern);
    }
    cwd.filter(|cwd| cwd.is_absolute())
        .map(|cwd| cwd.join(pattern))
}

/// Removes the coverage profile of a process this harness killed, once it has been reaped.
///
/// A process killed while it is ending can leave its profile cut short, and one such file
/// makes the whole run's merge fail. Its counts are worth less than the merge, so whatever it
/// left is dropped. A process that ended on its own keeps its profile. Does nothing when this
/// run collects no coverage.
pub fn discard_killed_profile(pid: u32) {
    if let Some(pattern) = coverage_profile() {
        for profile in profiles_of(&pattern, pid) {
            let _ = std::fs::remove_file(profile);
        }
    }
}

/// One piece of an `LLVM_PROFILE_FILE` file name.
enum Piece {
    Text(char),
    Pid,
    Module,
}

/// The files `pid` wrote under an `LLVM_PROFILE_FILE` pattern: those in the pattern's folder
/// whose whole name is the pattern with `pid` for `%p` and a module signature for `%m` or
/// `%<n>m`. A pattern without `%p`, with a specifier before it, or with any other specifier
/// matches nothing, so a file the process did not write as a profile is never selected.
fn profiles_of(pattern: &Path, pid: u32) -> Vec<PathBuf> {
    let Some(pieces) = pattern
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(name_pieces)
    else {
        return Vec::new();
    };
    let pid = pid.to_string();
    let Some(entries) = pattern.parent().and_then(|dir| std::fs::read_dir(dir).ok()) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name_matches(&pieces, name, &pid))
        })
        .collect()
}

/// The pieces of a pattern's file name, or `None` when the name cannot tell one process's
/// profile from another's.
fn name_pieces(name: &str) -> Option<Vec<Piece>> {
    let mut pieces = Vec::new();
    let mut chars = name.chars().peekable();
    let mut named_pid = false;
    while let Some(c) = chars.next() {
        if c != '%' {
            pieces.push(Piece::Text(c));
            continue;
        }
        let mut numbered = false;
        while chars.next_if(char::is_ascii_digit).is_some() {
            numbered = true;
        }
        match chars.next()? {
            '%' if !numbered => pieces.push(Piece::Text('%')),
            'p' if !numbered => {
                pieces.push(Piece::Pid);
                named_pid = true;
            }
            'm' if named_pid => pieces.push(Piece::Module),
            _ => return None,
        }
    }
    named_pid.then_some(pieces)
}

/// Whether all of `name` is the pattern filled in with `pid`.
fn name_matches(pieces: &[Piece], name: &str, pid: &str) -> bool {
    match pieces.split_first() {
        None => name.is_empty(),
        Some((Piece::Text(c), rest)) => name
            .strip_prefix(*c)
            .is_some_and(|name| name_matches(rest, name, pid)),
        Some((Piece::Pid, rest)) => name
            .strip_prefix(pid)
            .is_some_and(|name| name_matches(rest, name, pid)),
        Some((Piece::Module, rest)) => (1..=name.len()).any(|end| {
            name.is_char_boundary(end)
                && is_module_signature(&name[..end])
                && name_matches(rest, &name[end..], pid)
        }),
    }
}

/// A module signature as the runtime writes it: digits, then `_` and a pool index when the
/// pattern numbers its pool.
fn is_module_signature(text: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    match text.split_once('_') {
        Some((signature, index)) => digits(signature) && digits(index),
        None => digits(text),
    }
}

/// The executable path for scripts run inside an isolated terminal.
pub const BINARY: &str = env!("CARGO_BIN_EXE_talaria");

/// For cases that explicitly exercise the absence of HOME.
pub fn command_without_home() -> Command {
    let mut command = Command::new(BINARY);
    command.env_clear();
    if let Some(profile) = coverage_profile() {
        command.env("LLVM_PROFILE_FILE", profile);
    }
    command
}

/// Supply the test's own home and drop inherited Talaria overrides, including the recording path.
pub fn command(home: &Path) -> Command {
    let mut command = command_without_home();
    command.env("HOME", home);
    if let Some(path) = std::env::var_os("PATH") {
        command.env("PATH", path);
    }
    command
}

/// Run the binary once before the first timed launch. Cargo links a new file for the binary on
/// every run, and the operating system checks a new file when it first runs, which can add
/// several hundred milliseconds to that one launch; the time bound is for the program, not
/// for that check.
fn warm_up() {
    static WARM: Once = Once::new();
    WARM.call_once(|| {
        let _ = warm_up_command().status();
    });
}

/// The warm-up launch. It runs in the directory the tests were started in, so it must be told
/// where coverage goes or it leaves a profile there.
fn warm_up_command() -> Command {
    let mut command = command_without_home();
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// The coverage profiles a process left in `dir` under LLVM's default name, which ends in the
/// process id. A child that was told where coverage goes leaves none.
pub fn default_profiles_of(pid: u32, dir: &Path) -> Vec<PathBuf> {
    let ending = format!("_{pid}.profraw");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with(&ending))
        })
        .collect()
}

/// The binary with no terminal: standard input is null, output and error are pipes.
pub fn talaria(args: &[&str], home: &Path) -> Command {
    let mut command = command(home);
    command
        .args(args)
        .current_dir(home)
        .env("PATH", search_path(None))
        .env("HERMES_HOME", home)
        .env("TMPDIR", home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

pub fn captured(mut command: Command, limit: Duration) -> Output {
    let mut child = command.spawn().expect("spawn talaria");
    let mut stdout = child.stdout.take().expect("stdout");
    let mut stderr = child.stderr.take().expect("stderr");
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let _ = stdout.read_to_end(&mut out);
        let _ = stderr.read_to_end(&mut err);
        (out, err)
    });
    let status = wait_child(&mut child, limit);
    let (out, err) = reader.join().unwrap_or_default();
    Output {
        status,
        stdout: out,
        stderr: err,
    }
}

fn wait_child(child: &mut std::process::Child, limit: Duration) -> std::process::ExitStatus {
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().expect("try_wait") {
            return status;
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let status = child.wait().expect("wait after kill");
            discard_killed_profile(child.id());
            return status;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What a finished pseudo-terminal run left behind.
pub struct Screen {
    pub text: String,
    pub exit_code: Option<u32>,
    pub signal: Option<String>,
    pub termios: String,
}

/// How a run is set up. The binary gets a clean environment: `HERMES_HOME` and `HOME` are the
/// given folder, and `PATH` is the system path behind an optional folder of stand-in programs.
pub struct Launch {
    args: Vec<String>,
    home: PathBuf,
    path_prefix: Option<PathBuf>,
    rows: u16,
    cols: u16,
    script: Option<String>,
    hermes_home: Option<PathBuf>,
    cwd: Option<PathBuf>,
    answer_queries: bool,
    extra_env: Vec<(String, String)>,
}

impl Launch {
    pub fn new(home: &Path) -> Self {
        Self {
            args: Vec::new(),
            home: home.to_path_buf(),
            path_prefix: None,
            rows: 30,
            cols: 100,
            script: None,
            hermes_home: None,
            cwd: None,
            answer_queries: false,
            extra_env: Vec::new(),
        }
    }

    pub fn args(mut self, args: &[&str]) -> Self {
        self.args = args.iter().map(|arg| (*arg).to_string()).collect();
        self
    }

    /// Put this folder of stand-in programs first on `PATH`.
    pub fn path_prefix(mut self, dir: &Path) -> Self {
        self.path_prefix = Some(dir.to_path_buf());
        self
    }

    pub fn size(mut self, rows: u16, cols: u16) -> Self {
        self.rows = rows;
        self.cols = cols;
        self
    }

    /// Use this Hermes home (a running gateway's) instead of the given folder. `HOME` stays the
    /// given folder, so no user configuration file is read.
    pub fn hermes_home(mut self, dir: &Path) -> Self {
        self.hermes_home = Some(dir.to_path_buf());
        self
    }

    /// Answer the binary's start-up terminal queries as a real terminal does (cursor position,
    /// synchronized output supported, no keyboard enhancement, device attributes), so the
    /// binary does not wait out its reply deadline.
    pub fn answer_queries(mut self) -> Self {
        self.answer_queries = true;
        self
    }

    /// Start in this folder instead of the given one.
    pub fn cwd(mut self, dir: &Path) -> Self {
        self.cwd = Some(dir.to_path_buf());
        self
    }

    /// Run `sh -c <script>` instead of the binary. The script names the binary itself.
    pub fn script(mut self, script: &str) -> Self {
        self.script = Some(script.to_string());
        self
    }

    /// Set one more variable in the child's clean environment.
    pub fn env(mut self, key: &str, value: &str) -> Self {
        self.extra_env.push((key.to_owned(), value.to_owned()));
        self
    }

    pub fn spawn(self) -> Terminal {
        warm_up();
        let pair = native_pty_system()
            .openpty(PtySize {
                rows: self.rows,
                cols: self.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("pty");
        let mut command = match &self.script {
            Some(script) => {
                let mut command = CommandBuilder::new("/bin/sh");
                command.arg("-c");
                command.arg(script);
                command
            }
            None => {
                let mut command = CommandBuilder::new(BINARY);
                for arg in &self.args {
                    command.arg(arg);
                }
                command
            }
        };
        command.cwd(self.cwd.as_ref().unwrap_or(&self.home));
        command.env_clear();
        command.env("PATH", search_path(self.path_prefix.as_deref()));
        command.env("HOME", &self.home);
        command.env(
            "HERMES_HOME",
            self.hermes_home.as_ref().unwrap_or(&self.home),
        );
        command.env("TMPDIR", &self.home);
        if let Some(profile) = coverage_profile() {
            command.env("LLVM_PROFILE_FILE", profile);
        }
        for (key, value) in &self.extra_env {
            command.env(key, value);
        }
        let spawned = Instant::now();
        let child = pair.slave.spawn_command(command).expect("spawn in pty");
        let mut reader = pair.master.try_clone_reader().expect("reader");
        let writer = Arc::new(Mutex::new(pair.master.take_writer().expect("writer")));
        let parser = Arc::new(Mutex::new(vt100::Parser::new(self.rows, self.cols, 200)));
        let changed = Arc::new(Condvar::new());
        let raw = Arc::new(Mutex::new(Vec::new()));
        let first_screen = Arc::new(Mutex::new(None));
        let reading = {
            let parser = Arc::clone(&parser);
            let changed = Arc::clone(&changed);
            let raw = Arc::clone(&raw);
            let first_screen = Arc::clone(&first_screen);
            let writer = Arc::clone(&writer);
            let answer_queries = self.answer_queries;
            std::thread::spawn(move || {
                let mut answered = false;
                let mut unshown = Unshown::default();
                let mut chunk = [0u8; 4096];
                loop {
                    let count = match reader.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(count) => count,
                    };
                    let read_at = Instant::now();
                    // Taken before the bytes are counted, so whoever has seen them counted and
                    // then asks for the screen gets one that includes them.
                    let mut parser = lock(&parser);
                    lock(&raw).extend_from_slice(&chunk[..count]);
                    parser.process(&unshown.shown_after(&chunk[..count]));
                    changed.notify_all();
                    if answer_queries && !answered {
                        let seen = lock(&raw);
                        if seen
                            .windows(QUERY_MARK.len())
                            .any(|window| window == QUERY_MARK)
                        {
                            answered = true;
                            let (row, column) = parser.screen().cursor_position();
                            let reply =
                                format!("\x1b[{};{}R\x1b[?2026;2$y\x1b[?62;c", row + 1, column + 1);
                            let mut out = lock(&writer);
                            let _ = out.write_all(reply.as_bytes());
                            let _ = out.flush();
                        }
                    }
                    let mut first = lock(&first_screen);
                    if first.is_none() && !parser.screen().contents().trim().is_empty() {
                        *first = Some(read_at);
                    }
                }
            })
        };
        Terminal {
            pid: child.process_id(),
            child,
            master: pair.master,
            slave: Some(pair.slave),
            reading,
            writer,
            parser,
            changed,
            raw,
            first_screen,
            spawned,
        }
    }
}

/// A running binary inside a pseudo-terminal, with a `vt100` screen that follows its output.
pub struct Terminal {
    child: Box<dyn Child + Send + Sync>,
    master: Box<dyn MasterPty + Send>,
    slave: Option<Box<dyn SlavePty + Send>>,
    reading: std::thread::JoinHandle<()>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    parser: Arc<Mutex<vt100::Parser>>,
    changed: Arc<Condvar>,
    raw: Arc<Mutex<Vec<u8>>>,
    first_screen: Arc<Mutex<Option<Instant>>>,
    spawned: Instant,
    pid: Option<u32>,
}

/// How the child ended.
pub struct Exit {
    pub code: Option<u32>,
    pub signal: Option<String>,
    pub timed_out: bool,
}

impl Terminal {
    /// The process id of what was spawned: the binary, or the shell when a script runs.
    pub fn pid(&self) -> u32 {
        self.pid.expect("the child has a process id")
    }

    /// When the harness spawned the child.
    pub fn spawned_at(&self) -> Instant {
        self.spawned
    }

    /// The screen as text, lines trimmed on the right.
    pub fn screen_text(&self) -> String {
        lock(&self.parser).screen().contents()
    }

    /// Check the current screen and wake on output from the continuous PTY reader.
    pub fn wait_screen(&self, limit: Duration, ready: impl Fn(&str) -> bool) -> bool {
        let (_parser, result) = self
            .changed
            .wait_timeout_while(lock(&self.parser), limit, |p| {
                !ready(&p.screen().contents())
            })
            .expect("screen reader");
        !result.timed_out()
    }

    pub fn screen(&self) -> vt100::Screen {
        lock(&self.parser).screen().clone()
    }

    pub fn resize(&self, rows: u16, cols: u16) {
        let mut parser = lock(&self.parser);
        parser.screen_mut().set_size(rows, cols);
        self.master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("resize test terminal");
    }

    /// Every row the terminal holds, oldest first: the scrollback rows, then the screen's rows,
    /// each trimmed on the right.
    pub fn history_and_screen(&self) -> Vec<String> {
        let mut parser = lock(&self.parser);
        let screen = parser.screen_mut();
        let (_, cols) = screen.size();
        screen.set_scrollback(usize::MAX);
        let held = screen.scrollback();
        let mut rows = Vec::new();
        // Scrolled back by `offset` rows, the first screen row shows the row that many rows
        // above the screen.
        for offset in (1..=held).rev() {
            screen.set_scrollback(offset);
            rows.push(screen.rows(0, cols).next().unwrap_or_default());
        }
        screen.set_scrollback(0);
        rows.extend(screen.rows(0, cols));
        rows.into_iter()
            .map(|row| row.trim_end().to_owned())
            .collect()
    }

    /// Every byte the child has written so far.
    pub fn raw_output(&self) -> Vec<u8> {
        lock(&self.raw).clone()
    }

    /// When the first read that left the screen non-empty returned.
    pub fn first_screen_at(&self) -> Option<Instant> {
        *lock(&self.first_screen)
    }

    pub fn exited(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }

    /// Wait for the first non-empty screen, the child's exit, or the limit. Returns the time
    /// from spawn to that screen.
    pub fn wait_first_frame(&mut self, limit: Duration) -> Option<Duration> {
        let deadline = Instant::now() + limit;
        loop {
            if let Some(at) = self.first_screen_at() {
                return Some(at.saturating_duration_since(self.spawned));
            }
            if self.exited() || Instant::now() >= deadline {
                return self
                    .first_screen_at()
                    .map(|at| at.saturating_duration_since(self.spawned));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Wait until the screen shows this text. False when the limit passes first. The child's
    /// exit does not end the wait: its last output can still be on the way through the reader
    /// thread.
    pub fn wait_for_text(&mut self, needle: &str, limit: Duration) -> bool {
        self.wait_screen(limit, |screen| screen.contains(needle))
    }

    /// Write keys to the terminal, as typed.
    pub fn type_keys(&mut self, keys: &str) {
        let mut out = lock(&self.writer);
        let _ = out.write_all(keys.as_bytes());
        let _ = out.flush();
    }

    /// Type a line into the composer, and send it with an Enter of its own. The draft has to show
    /// all of it first: the list of suggestions names a whole command after its first letters. An
    /// Enter within 120 ms of the last fast letter is part of a paste, and adds a line.
    pub fn type_line(&mut self, text: &str) {
        self.type_keys(text);
        assert!(
            self.wait_for_text(&format!("› {text}"), Duration::from_secs(10)),
            "{text:?} was not drawn:\n{}",
            self.screen_text()
        );
        std::thread::sleep(Duration::from_millis(250));
        self.type_keys("\r");
    }

    /// Wait for the child to exit; kill it if the limit passes first.
    pub fn wait_exit(&mut self, limit: Duration) -> Exit {
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().expect("try_wait") {
                return Exit {
                    code: Some(status.exit_code()),
                    signal: status.signal().map(str::to_string),
                    timed_out: false,
                };
            }
            if started.elapsed() > limit {
                let killed = self.kill_all();
                let status = self.child.wait().ok();
                killed.into_iter().for_each(discard_killed_profile);
                return Exit {
                    code: status.as_ref().map(portable_pty::ExitStatus::exit_code),
                    signal: status.and_then(|state| state.signal().map(str::to_string)),
                    timed_out: true,
                };
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Wait for the exit, read the output to its end, and return the screen and the terminal
    /// flags.
    pub fn finish(mut self, limit: Duration) -> Screen {
        let exit = self.wait_exit(limit);
        // Read before the last handle on the program's side is closed.
        let termios = self.termios();
        self.read_to_end();
        Screen {
            text: self.screen_text(),
            exit_code: exit.code,
            signal: exit.signal,
            termios,
        }
    }

    /// Close this side's handle on the ended program's terminal, so that the reader comes to
    /// the end of the output, and wait for it. A program left running in the background can
    /// hold the terminal open; then the output only has to pause.
    fn read_to_end(&mut self) {
        self.slave.take();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !self.reading.is_finished() {
            if Instant::now() >= deadline {
                self.settle();
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Wait until no output has arrived for a short while.
    pub fn settle(&self) {
        let mut last = self.raw_output().len();
        let mut quiet_since = Instant::now();
        let started = Instant::now();
        while quiet_since.elapsed() < Duration::from_millis(120)
            && started.elapsed() < Duration::from_secs(2)
        {
            std::thread::sleep(Duration::from_millis(10));
            let now = self.raw_output().len();
            if now != last {
                last = now;
                quiet_since = Instant::now();
            }
        }
    }

    /// The pseudo-terminal's flags as text, or empty when they cannot be read.
    pub fn termios(&self) -> String {
        self.master
            .get_termios()
            .map(|flags| format!("{flags:?}"))
            .unwrap_or_default()
    }

    /// The processes started by `parent`, directly.
    pub fn children_of(&self, parent: u32) -> Vec<u32> {
        process_table()
            .into_iter()
            .filter(|(_, ppid)| *ppid == parent)
            .map(|(pid, _)| pid)
            .collect()
    }

    /// Kills the child and everything it started. Returns the process ids it killed.
    fn kill_all(&mut self) -> Vec<u32> {
        let mut killed = Vec::new();
        if let Some(pid) = self.pid {
            for descendant in descendants(pid) {
                signal(descendant, "-KILL");
                killed.push(descendant);
            }
            killed.push(pid);
        }
        let _ = self.child.kill();
        killed
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let killed = self.kill_all();
            let _ = self.child.wait();
            killed.into_iter().for_each(discard_killed_profile);
        } else if let Some(pid) = self.pid {
            for descendant in descendants(pid) {
                signal(descendant, "-KILL");
                discard_killed_profile(descendant);
            }
        }
    }
}

fn process_table() -> Vec<(u32, u32)> {
    let Ok(output) = Command::new("ps")
        .args(["-A", "-o", "pid=", "-o", "ppid="])
        .output()
    else {
        return Vec::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let pid = parts.next()?.parse().ok()?;
            let ppid = parts.next()?.parse().ok()?;
            Some((pid, ppid))
        })
        .collect()
}

fn descendants(root: u32) -> Vec<u32> {
    let table = process_table();
    let mut found = Vec::new();
    let mut frontier = vec![root];
    while let Some(parent) = frontier.pop() {
        for (pid, ppid) in &table {
            if *ppid == parent && !found.contains(pid) {
                found.push(*pid);
                frontier.push(*pid);
            }
        }
    }
    found
}

/// The names of the flags set in the `Debug` text of a pseudo-terminal's `local_flags`.
pub fn local_flags(termios: &str) -> Vec<String> {
    let Some(start) = termios.find("local_flags") else {
        return Vec::new();
    };
    let rest = &termios[start..];
    let end = rest.find(')').unwrap_or(rest.len());
    let section = &rest[..end];
    let open = section.find('(').map_or(0, |index| index + 1);
    section[open..]
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}

/// True when the flags show the terminal in its normal mode: line editing and echo on.
pub fn cooked_mode(termios: &str) -> bool {
    let flags = local_flags(termios);
    flags.iter().any(|name| name == "ICANON") && flags.iter().any(|name| name == "ECHO")
}

/// Run the binary in a pseudo-terminal, wait for its first frame (or its exit, or two seconds),
/// then type the keys, and wait for the exit.
pub fn pty_run(
    args: &[&str],
    home: &Path,
    rows: u16,
    cols: u16,
    keys: &str,
    limit: Duration,
) -> Screen {
    let mut terminal = Launch::new(home).args(args).size(rows, cols).spawn();
    terminal.wait_first_frame(Duration::from_secs(2).min(limit));
    if !keys.is_empty() && !terminal.exited() {
        terminal.type_keys(keys);
    }
    terminal.finish(limit)
}

/// Poll for a file to appear and keep the first time it was seen.
pub struct FileWatch {
    seen: Arc<Mutex<Option<Instant>>>,
    stop: Arc<AtomicBool>,
}

impl FileWatch {
    pub fn start(path: &Path) -> Self {
        let seen = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let path = path.to_path_buf();
        {
            let seen = Arc::clone(&seen);
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    if path.exists() {
                        *lock(&seen) = Some(Instant::now());
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
        }
        Self { seen, stop }
    }

    /// When the file was first seen, which is never before it was written.
    pub fn seen_at(&self) -> Option<Instant> {
        *lock(&self.seen)
    }
}

impl Drop for FileWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub fn signal(pid: u32, name: &str) {
    let _ = Command::new("/bin/kill")
        .args([name, &pid.to_string()])
        .status();
}

#[cfg(test)]
mod whole_frame_tests {
    use super::Unshown;

    #[test]
    fn a_redraw_is_shown_only_once_it_is_whole() {
        let output = b"a\x1b[?2026$p\x1b[?2026hold\x1b[?2026lb\x1b[?2026h\x1b[1mnew\x1b[?2026lc";
        for size in 1..=output.len() {
            let mut unshown = Unshown::default();
            let mut screen = Vec::new();
            for piece in output.chunks(size) {
                screen.extend(unshown.shown_after(piece));
                let text = String::from_utf8_lossy(&screen);
                assert_eq!(
                    text.matches("\x1b[?2026h").count(),
                    text.matches("\x1b[?2026l").count(),
                    "part of a redraw is on the screen in pieces of {size}: {text:?}"
                );
            }
            assert_eq!(screen, output, "in pieces of {size}");
        }
    }
}

#[cfg(test)]
mod coverage_profile_tests {
    use super::absolute_profile;
    use std::path::{Path, PathBuf};

    fn resolve(inherited: Option<&str>, cwd: Option<&str>) -> Option<PathBuf> {
        absolute_profile(inherited.map(Into::into), cwd.map(PathBuf::from))
    }

    #[test]
    fn the_pattern_is_passed_on_absolute_with_its_specifiers_untouched() {
        let absolute = "/cov/cli-%p-%24m-100%%.profraw";
        assert_eq!(
            resolve(Some(absolute), Some("/work")).as_deref(),
            Some(Path::new(absolute))
        );
        assert_eq!(
            resolve(
                Some("cov/cli-%p-%24m-100%%.profraw"),
                Some("/work/crates/talaria-cli")
            )
            .as_deref(),
            Some(Path::new(
                "/work/crates/talaria-cli/cov/cli-%p-%24m-100%%.profraw"
            ))
        );
    }

    /// Under a coverage run the binary is instrumented and writes a profile when it ends.
    /// Outside one this passes trivially; the path rules above are tested either way.
    #[test]
    fn scrubbed_launches_leave_no_profile_where_the_tests_were_started() {
        let package = Path::new(env!("CARGO_MANIFEST_DIR"));
        let here = std::env::current_dir().expect("working directory");
        let home = tempfile::tempdir().expect("home");
        let mut pids = Vec::new();
        for mut command in [
            super::warm_up_command(),
            super::talaria(&["--version"], home.path()),
        ] {
            let mut child = command.spawn().expect("spawn talaria");
            pids.push(child.id());
            assert!(child.wait().expect("talaria exit").success());
        }
        for pid in pids {
            for dir in [package, here.as_path(), home.path()] {
                assert_eq!(
                    super::default_profiles_of(pid, dir),
                    Vec::<PathBuf>::new(),
                    "process {pid} wrote a profile into {}",
                    dir.display()
                );
            }
        }
    }

    #[test]
    fn only_the_killed_process_loses_its_profile() {
        let dir = tempfile::tempdir().expect("collector");
        let pattern = dir.path().join("run-%p-%24m.profraw");
        for name in [
            "run-412-9001_0.profraw",
            "run-412-9002_3.profraw",
            "run-4120-9001_0.profraw",
            "run-41-9001_0.profraw",
            "other-412-9001_0.profraw",
            // Files that share the prefix and process id but are not this pattern's profiles.
            "run-412.log",
            "run-412-9001_0.log",
            "run-412-9001_0.profraw.log",
            "run-412-crash.profraw",
            "run-412-9001_0-extra.profraw",
        ] {
            std::fs::write(dir.path().join(name), b"profile").expect("profile");
        }
        let mut mine: Vec<String> = super::profiles_of(&pattern, 412)
            .iter()
            .map(|path| {
                path.file_name()
                    .expect("name")
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        mine.sort();
        assert_eq!(mine, ["run-412-9001_0.profraw", "run-412-9002_3.profraw"]);
        for kept in ["run-412.log", "run-412-9001_0.log", "run-412-crash.profraw"] {
            assert!(dir.path().join(kept).is_file(), "{kept} is still there");
        }
        // Without a process id in the name there is no telling whose file is whose.
        for unusable in ["run-%24m.profraw", "%24m-%p.profraw", "one-file.profraw"] {
            assert_eq!(
                super::profiles_of(&dir.path().join(unusable), 412),
                Vec::<PathBuf>::new(),
                "{unusable}"
            );
        }
    }

    #[test]
    fn nothing_is_passed_on_without_a_usable_destination() {
        assert_eq!(resolve(None, Some("/work")), None);
        assert_eq!(resolve(Some(""), Some("/work")), None);
        assert_eq!(resolve(Some("relative-%p-%m.profraw"), None), None);
        assert_eq!(
            resolve(Some("relative-%p-%m.profraw"), Some("also/relative")),
            None
        );
    }
}
