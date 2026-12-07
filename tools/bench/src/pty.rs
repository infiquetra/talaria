//! Run a program to completion in a pseudo-terminal.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::error::BenchError;
use std::io::{Read, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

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

/// The files `pid` wrote under an `LLVM_PROFILE_FILE` pattern: those in the pattern's folder
/// whose names start as the pattern does with the process id filled in. A pattern that does
/// not name the process, or names something else first, matches nothing.
fn profiles_of(pattern: &Path, pid: u32) -> Vec<PathBuf> {
    let Some((before, _)) = pattern
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.split_once("%p"))
    else {
        return Vec::new();
    };
    if before.contains('%') {
        return Vec::new();
    }
    let prefix = format!("{before}{pid}");
    let Some(entries) = pattern.parent().and_then(|dir| std::fs::read_dir(dir).ok()) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_prefix(&prefix))
                .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
        })
        .collect()
}

pub(crate) struct Process {
    pub child: Box<dyn portable_pty::Child + Send + Sync>,
    pub writer: Box<dyn Write + Send>,
    pub output: mpsc::Receiver<(Instant, Vec<u8>)>,
    pub started: Instant,
    _master: Box<dyn portable_pty::MasterPty + Send>,
    _home: tempfile::TempDir,
    reader: Option<std::thread::JoinHandle<()>>,
}

impl Process {
    pub fn spawn(
        binary: &Path,
        args: &[String],
        env: &[(String, String)],
        size: (u16, u16),
    ) -> Result<Self, BenchError> {
        if cfg!(windows) {
            return Err(BenchError::UnsupportedOs);
        }
        let home = tempfile::tempdir().map_err(|_| BenchError::Io("temporary home".into()))?;
        let pair = portable_pty::native_pty_system()
            .openpty(portable_pty::PtySize {
                rows: size.1,
                cols: size.0,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|_| BenchError::PtyUnavailable("open".into()))?;
        let mut command = portable_pty::CommandBuilder::new(binary);
        command.args(args);
        command.env_clear();
        for (key, value) in [
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
            ("LANG", "C.UTF-8"),
        ] {
            command.env(key, value);
        }
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        command.env("HOME", home.path());
        if let Some(profile) = coverage_profile() {
            command.env("LLVM_PROFILE_FILE", profile);
        }
        for (key, value) in env {
            if !key.starts_with("HERMES") && key != "HOME" {
                command.env(key, value);
            }
        }
        // Acquire fallible handles before spawning, so every spawned child has a guard.
        let writer = pair
            .master
            .take_writer()
            .map_err(|_| BenchError::PtyUnavailable("writer".into()))?;
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|_| BenchError::PtyUnavailable("reader".into()))?;
        let started = Instant::now();
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|_| BenchError::PtyUnavailable("spawn".into()))?;
        drop(pair.slave);
        let (tx, output) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            let mut bytes = [0; 16384];
            while let Ok(n) = reader.read(&mut bytes) {
                if n == 0 || tx.send((Instant::now(), bytes[..n].to_vec())).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            writer,
            output,
            started,
            _master: pair.master,
            _home: home,
            reader: Some(reader),
        })
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let running = matches!(self.child.try_wait(), Ok(None));
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let (true, Some(pid)) = (running, self.child.process_id()) {
            discard_killed_profile(pid);
        }
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

#[derive(Debug)]
pub struct PtyRun {
    pub output: Vec<u8>,
    pub exit_code: Option<i32>,
}

pub fn run_in_pty(
    binary: &Path,
    args: &[String],
    env: &[(String, String)],
    size: (u16, u16),
) -> Result<PtyRun, BenchError> {
    let mut process = Process::spawn(binary, args, env, size)?;
    let mut output = Vec::new();
    let mut emulator = crate::Emulator::new(size.1, size.0);
    let mut responder = crate::ResponderState::new();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Ok((_, chunk)) = process.output.recv_timeout(Duration::from_millis(10)) {
            let answers = crate::answer_queries(&mut responder, &chunk, &mut emulator);
            let _ = process.writer.write_all(&answers.reply);
            output.extend(chunk);
        }
        if let Ok(Some(status)) = process.child.try_wait() {
            while let Ok((_, chunk)) = process.output.recv_timeout(Duration::from_millis(250)) {
                output.extend(chunk);
            }
            return Ok(PtyRun {
                output,
                exit_code: Some(status.exit_code() as i32),
            });
        }
        if Instant::now() >= deadline {
            return Ok(PtyRun {
                output,
                exit_code: None,
            });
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
        let absolute = "/cov/bench-%p-%24m-100%%.profraw";
        assert_eq!(
            resolve(Some(absolute), Some("/work")).as_deref(),
            Some(Path::new(absolute))
        );
        assert_eq!(
            resolve(
                Some("cov/bench-%p-%24m-100%%.profraw"),
                Some("/work/tools/bench")
            )
            .as_deref(),
            Some(Path::new(
                "/work/tools/bench/cov/bench-%p-%24m-100%%.profraw"
            ))
        );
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
