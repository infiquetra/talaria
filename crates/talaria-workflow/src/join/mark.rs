//! Finding everything that a check started, also what left its process group. `timeout 900 …` makes
//! a group of its own, and so does a test that starts a server.
//!
//! The check has a variable in its environment that names the folder it belongs to, and whatever it
//! starts inherits that. Somebody who takes it out on purpose is not found, and macOS hides the
//! environment of its own programs. So the process group is ended as well.
//!
//! Many servers write their state over the place where their environment was. Linux shows what such
//! a process works on, and that tells whose it is. On macOS it is not found.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use sha2::{Digest, Sha256};

pub(crate) use system::start_of;
#[cfg(any(target_os = "linux", target_os = "android"))]
use system::{Seen, is_environment};

/// How long what was asked to end has for it, and what was killed.
pub(crate) const GRACE: Duration = Duration::from_secs(5);
/// The checks around this one stand there too: Talaria's own tests run in a check as well.
const NAME: &str = "TALARIA_CHECK";

/// The mark of every check that runs in one folder.
#[derive(Clone, Debug)]
#[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]
pub(crate) struct Mark {
    id: String,
    /// What the checks have: their folder, their output and their locks.
    place: PathBuf,
    /// When the check began that is to end, in ticks since the machine started.
    since: Option<u64>,
}

impl Mark {
    /// `place` is a real path.
    pub fn of(place: &Path) -> Self {
        let digest = Sha256::digest(place.as_os_str().as_encoded_bytes());
        Self {
            id: hex::encode(&digest[..12]),
            place: place.to_owned(),
            since: None,
        }
    }

    /// To end a check whose first process has this [`start_of`], also what wrote over the mark.
    pub fn since(&self, start: Option<&str>) -> Self {
        Self {
            since: start.and_then(system::ticks),
            ..self.clone()
        }
    }

    /// The variable for the environment of the check.
    pub fn variable(&self) -> (&'static str, String) {
        let around = std::env::var(NAME).unwrap_or_default();
        (NAME, format!("{around}:{}:", self.id))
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

    /// End what a killed Talaria left of a check: `id` is the number of its first process and of its
    /// group. The system gives a number to others later, so the group is only ended when that
    /// process is still there.
    pub fn end_rest(&self, id: u32, start: &str) {
        let is_there = start_of(id).as_deref() == Some(start);
        self.since(Some(start)).end();
        if is_there {
            end_group(id);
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
        let mark = format!(":{}:", self.id);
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
        let (mut found, mut overwritten, mut others) = (Vec::new(), Vec::new(), Vec::new());
        for id in ids {
            // Those of other people cannot be read, and what has ended has none.
            match std::fs::read(format!("/proc/{id}/environ")) {
                Ok(text) if self.is_in(&text) => found.push(id),
                Ok(text) if text.is_empty() => {}
                Ok(text) if is_environment(&text) => others.push(id),
                Ok(_) => overwritten.push(id),
                Err(_) => {}
            }
        }
        if let Some(since) = self.since
            && !overwritten.is_empty()
        {
            let others: Vec<Seen> = others.into_iter().filter_map(Seen::of).collect();
            let is_mine = |id: &i32| self.is_at_work(*id, since, &others);
            found.extend(overwritten.into_iter().filter(is_mine));
        }
        found
    }

    /// Whether this process, whose environment is gone, belongs to the check that began at `since`:
    /// it began later and has something of the check open. A person's editor can have such helpers
    /// too. They are in one group or terminal with a process that shows that it has no mark.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn is_at_work(&self, id: i32, since: u64, others: &[Seen]) -> bool {
        let own = i32::try_from(std::process::id()).unwrap_or_default();
        let (Some(seen), Some(this)) = (Seen::of(id), Seen::of(own)) else {
            return false;
        };
        let is_with = |other: &Seen| {
            other.group == seen.group
                || (other.session == seen.session && seen.session != this.session)
        };
        if id == own || seen.start < since || others.iter().any(is_with) {
            return false;
        }
        let open = std::fs::read_dir(format!("/proc/{id}/fd"));
        let open = open.into_iter().flatten().flatten();
        let mut links = open
            .map(|entry| entry.path())
            .chain([format!("/proc/{id}/cwd").into()]);
        links.any(|link| std::fs::read_link(link).is_ok_and(|to| to.starts_with(&self.place)))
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

/// What the system tells about processes.
#[cfg(any(target_os = "linux", target_os = "android"))]
mod system {
    use std::fs;

    pub(super) struct Seen {
        pub group: i32,
        pub session: i32,
        /// In ticks since the machine started.
        pub start: u64,
    }
    impl Seen {
        pub fn of(id: i32) -> Option<Self> {
            let text = fs::read(format!("/proc/{id}/stat")).ok()?;
            let text = String::from_utf8_lossy(&text);
            // The name before this can have anything in it.
            let mut fields = text.rsplit_once(')')?.1.split_whitespace();
            Some(Self {
                group: fields.nth(2)?.parse().ok()?,
                session: fields.next()?.parse().ok()?,
                start: fields.nth(15)?.parse().ok()?,
            })
        }
    }

    /// Whether this is the environment of a process, and not what it wrote over it.
    pub(super) fn is_environment(text: &[u8]) -> bool {
        text.split(|byte| *byte == 0).any(|entry| {
            let name = entry.split(|byte| *byte == b'=').next();
            let name = name.unwrap_or_default();
            let is_name = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_';
            !name.is_empty() && name.len() < entry.len() && name.iter().all(is_name)
        })
    }

    /// When this process began, which tells it from a later one with its number.
    pub(crate) fn start_of(id: u32) -> Option<String> {
        let seen = Seen::of(i32::try_from(id).ok()?)?;
        Some(format!("{} {}", seen.start, this_start()?))
    }

    /// This start of the machine. The ticks begin again with the next one.
    fn this_start() -> Option<String> {
        let id = fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
        Some(id.trim().to_owned())
    }

    /// The ticks in what [`start_of`] gave, unless the machine started again since.
    pub(super) fn ticks(start: &str) -> Option<u64> {
        let (ticks, machine) = start.split_once(' ')?;
        (this_start()? == machine).then_some(ticks.parse().ok()?)
    }
}
#[cfg(not(any(target_os = "linux", target_os = "android")))]
mod system {
    /// The same in another form. Where there is no `ps`, nothing is known to be the same process.
    pub(crate) fn start_of(id: u32) -> Option<String> {
        let listed = std::process::Command::new("ps")
            .args(["-o", "lstart=", "-p", &id.to_string()])
            .envs([("LC_ALL", "C"), ("TZ", "UTC")])
            .stdin(std::process::Stdio::null())
            .output();
        let start = String::from_utf8(listed.ok()?.stdout).ok()?;
        Some(start.trim().to_owned()).filter(|start| !start.is_empty())
    }

    pub(super) fn ticks(_start: &str) -> Option<u64> {
        None
    }
}

#[cfg(unix)]
fn end_group(id: u32) {
    use rustix::process::{Pid, Signal, kill_process_group};
    // For the first two numbers the system would signal other processes than one group.
    let Some(group) = i32::try_from(id).ok().filter(|id| *id > 1) else {
        return;
    };
    if let Some(group) = Pid::from_raw(group) {
        let _ = kill_process_group(group, Signal::KILL);
    }
}
#[cfg(not(unix))]
fn end_group(_id: u32) {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{
        os::unix::process::CommandExt,
        process::{Child, Command},
    };

    /// A process that wrote over its environment, in `folder`.
    fn server(folder: &Path) -> Child {
        let mut server = Command::new("perl");
        let server = server.args(["-e", "$0 = \"server: ready\"; sleep 60"]);
        let server = server.current_dir(folder).process_group(0).spawn().unwrap();
        let is_there = || {
            let text = std::fs::read(format!("/proc/{}/environ", server.id())).unwrap();
            text.is_empty() || is_environment(&text)
        };
        let started = Instant::now();
        while is_there() {
            assert!(started.elapsed() < Duration::from_secs(60), "never ready");
            std::thread::sleep(Duration::from_millis(10));
        }
        server
    }

    #[test]
    fn only_what_began_after_the_check_and_works_in_its_place_is_the_checks() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let (place, elsewhere) = (root.join("place"), root.join("place-2"));
        std::fs::create_dir(&place).unwrap();
        std::fs::create_dir(&elsewhere).unwrap();
        let before = server(&place);
        std::thread::sleep(Duration::from_millis(50));
        let check = Command::new("sleep").arg("60").spawn().unwrap();
        let start = start_of(check.id()).unwrap();
        let mut all = [before, check, server(&elsewhere), server(&place)];
        let found = |start: Option<&str>| Mark::of(&place).since(start).carriers();
        let (now, never) = (found(Some(&start)), found(None));
        // The ticks of an earlier start of the machine tell nothing.
        let earlier = found(Some(&format!("{start}0")));
        for process in &mut all {
            process.kill().unwrap();
            process.wait().unwrap();
        }
        assert_eq!(now, [i32::try_from(all[3].id()).unwrap()]);
        assert_eq!((never, earlier), (Vec::new(), Vec::new()));
        assert_ne!(start_of(all[1].id()), Some(start));
    }
}
