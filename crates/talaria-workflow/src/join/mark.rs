//! Finding everything that a check started, also what left its process group. `timeout 900 …` makes
//! a group of its own, and so does a test that starts a server.
//!
//! The check has a variable in its environment that names the folder it belongs to, and whatever it
//! starts inherits that. Somebody who takes it out on purpose is not found, and macOS hides the
//! environment of its own programs. So the process group is ended as well.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use sha2::{Digest, Sha256};

/// How long what was asked to end has for it, and what was killed.
pub(crate) const GRACE: Duration = Duration::from_secs(5);
/// The checks around this one stand there too: Talaria's own tests run in a check as well.
const NAME: &str = "TALARIA_CHECK";

/// The mark of every check that runs in one folder.
#[derive(Clone, Debug)]
pub(crate) struct Mark(String);

impl Mark {
    pub fn of(place: &Path) -> Self {
        let digest = Sha256::digest(place.as_os_str().as_encoded_bytes());
        Self(hex::encode(&digest[..12]))
    }

    /// The variable for the environment of the check.
    pub fn variable(&self) -> (&'static str, String) {
        let around = std::env::var(NAME).unwrap_or_default();
        (NAME, format!("{around}:{}:", self.0))
    }

    /// End everything with the mark: ask first, then kill. It is no error when something stays.
    pub fn end(&self) {
        for (is_kill, wait) in [(false, GRACE), (true, GRACE)] {
            let until = Instant::now() + wait;
            loop {
                if !self.signal(is_kill) {
                    return;
                }
                if Instant::now() >= until {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    /// Send a signal to each process with the mark, and say whether there was one.
    #[cfg(unix)]
    pub fn signal(&self, is_kill: bool) -> bool {
        use rustix::process::{Pid, Signal, kill_process};
        let found = self.carriers();
        for id in found.iter().filter_map(|id| Pid::from_raw(*id)) {
            let signal = if is_kill { Signal::KILL } else { Signal::TERM };
            let _ = kill_process(id, signal);
            // One that stands still sees the signal when it goes on.
            let _ = kill_process(id, Signal::CONT);
        }
        !found.is_empty()
    }
    #[cfg(not(unix))]
    pub fn signal(&self, _is_kill: bool) -> bool {
        false
    }

    fn is_in(&self, text: &[u8]) -> bool {
        let mark = format!(":{}:", self.0);
        let start = format!("{NAME}=");
        let mut places = text.windows(start.len()).enumerate();
        places
            .find(|(_, part)| *part == start.as_bytes())
            .is_some_and(|(at, _)| {
                let value = &text[at + start.len()..];
                let end = value.iter().position(|byte| *byte == 0 || *byte == b' ');
                let value = &value[..end.unwrap_or(value.len())];
                value
                    .windows(mark.len())
                    .any(|part| part == mark.as_bytes())
            })
    }

    /// The processes with the mark. Those that have ended and wait for their parent have none.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn carriers(&self) -> Vec<i32> {
        let Ok(all) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        let ids = all.filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok());
        let is_mine = |id: &i32| {
            // Those of other people cannot be read.
            let environment = std::fs::read(format!("/proc/{id}/environ"));
            environment.is_ok_and(|text| self.is_in(&text))
        };
        ids.filter(is_mine).collect()
    }

    /// The system hides the environment of its own programs, such as `sh`. What they start shows it.
    #[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
    fn carriers(&self) -> Vec<i32> {
        let listed = std::process::Command::new("ps")
            .args(["-xEww", "-o", "pid=,command="])
            .stdin(std::process::Stdio::null())
            .output();
        let listed = listed.map(|output| output.stdout).unwrap_or_default();
        let lines = listed.split(|byte| *byte == b'\n');
        let ids = lines.filter(|line| self.is_in(line)).filter_map(|line| {
            let line = String::from_utf8_lossy(line);
            line.split_whitespace().next()?.parse().ok()
        });
        ids.collect()
    }

    #[cfg(not(unix))]
    fn carriers(&self) -> Vec<i32> {
        Vec::new()
    }
}

/// End this process group. Whoever calls this knows that something of the check is still there:
/// after a long time the number can be somebody else's.
#[cfg(unix)]
pub(crate) fn end_group(id: u32) {
    use rustix::process::{Pid, Signal, kill_process_group};
    let Some(group) = i32::try_from(id).ok().and_then(Pid::from_raw) else {
        return;
    };
    let _ = kill_process_group(group, Signal::KILL);
}
#[cfg(not(unix))]
pub(crate) fn end_group(_id: u32) {}

#[cfg(all(test, target_os = "linux"))]
mod r10 {
    use super::*;

    /// A check that ends while something it started is just beginning: `server & ` with a session of
    /// its own at the end of a script.
    #[test]
    fn r10_what_is_just_starting_ends_too() {
        let temp = tempfile::tempdir().unwrap();
        let (place, ids) = (temp.path().canonicalize().unwrap(), temp.path().join("ids"));
        let mark = Mark::of(&place);
        let lock = std::fs::File::create(place.join("lock")).unwrap();
        let stop = tokio_util::sync::CancellationToken::new();
        let command = format!(
            "for i in 1 2 3 4; do setsid -f sh -c 'echo $$ >> {}; exec sleep 20' </dev/null >/dev/null 2>&1; done",
            ids.display()
        );
        let rounds = 60;
        for _ in 0..rounds {
            let ran = crate::join::check::run(
                &command,
                &place,
                &place.join("log"),
                &lock,
                &mark,
                &stop,
                |_| Ok(()),
            );
            assert!(ran.is_ok());
        }
        std::thread::sleep(Duration::from_millis(500));
        let left = mark.carriers();
        for id in &left {
            let _ = std::process::Command::new("kill").args(["-9", &id.to_string()]).status();
        }
        let started = std::fs::read_to_string(&ids).unwrap_or_default().lines().count();
        assert!(
            left.is_empty(),
            "{} of the {} that {rounds} checks started still run after the checks ({started} came to their first line)",
            left.len(),
            rounds * 4
        );
    }
}
