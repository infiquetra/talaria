//! Running the check of a join: the person's command, on code that agents wrote.

use std::{
    fs::{self, File},
    io,
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

use super::mark::{GRACE, Mark, start_of};

/// How often to look whether the check has ended or is to stop.
const LOOK: Duration = Duration::from_millis(50);

/// How a check ended.
pub(crate) enum Ended {
    Itself(ExitStatus),
    /// It wanted the terminal, which it does not have, and was ended for that.
    Asking,
    /// The join is to stop, and the check was ended for that.
    Stopped,
}

/// Run `command` in `folder` until it ends, and tell `started` its process group. Whatever it
/// started and left running is ended with it: all of its group, and all that carries `mark`.
///
/// `lock` is its standard input. It is empty, and what outlives Talaria still holds it.
pub(crate) fn run(
    command: &str,
    folder: &Path,
    log: &Path,
    lock: &File,
    mark: &Mark,
    stop: &CancellationToken,
    started: impl FnOnce(u32) -> Result<(), String>,
) -> Result<Ended, String> {
    let cannot = |e: io::Error| format!("cannot run the check: {e}");
    // A file of its own, whatever other names the one of an earlier try has.
    match fs::remove_file(log) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(cannot(e)),
        _ => {}
    }
    let log = File::create_new(log).map_err(cannot)?;
    let mut shell = shell(command);
    shell
        .current_dir(folder)
        .stdin(Stdio::from(lock.try_clone().map_err(cannot)?))
        .stdout(Stdio::from(log.try_clone().map_err(cannot)?))
        .stderr(Stdio::from(log));
    let (name, value) = mark.variable();
    shell.env(name, value);
    // They can point Git at another repository or change what it does.
    for (name, _) in std::env::vars_os() {
        if name.as_encoded_bytes().starts_with(b"GIT_") {
            shell.env_remove(name);
        }
    }
    let mut child = shell.spawn().map_err(cannot)?;
    let mark = &mark.since(start_of(child.id()).as_deref());
    let noted = started(child.id());
    let ended = loop {
        match child.try_wait() {
            Ok(None) if asks(&child) => {
                end(&mut child, mark, GRACE);
                break Ok(Ended::Asking);
            }
            Ok(None) if noted.is_ok() && !stop.is_cancelled() => std::thread::sleep(LOOK),
            Ok(None) => {
                end(&mut child, mark, GRACE);
                break Ok(Ended::Stopped);
            }
            Ok(Some(status)) => {
                end(&mut child, mark, Duration::ZERO);
                break Ok(Ended::Itself(status));
            }
            Err(e) => {
                end(&mut child, mark, Duration::ZERO);
                break Err(cannot(e));
            }
        }
    };
    noted.and(ended)
}

#[cfg(unix)]
fn shell(command: &str) -> Command {
    use std::os::unix::process::CommandExt;
    let mut shell = Command::new("sh");
    shell.args(["-c", "--", command]).process_group(0);
    shell
}

/// Whether the check stands still because it wanted the terminal. Its group is not the one in the
/// foreground there, so the system stops it when it reads from the terminal or changes it. It
/// would stand there for ever, and its parent only learns of that by asking for stopped children.
#[cfg(unix)]
fn asks(child: &Child) -> bool {
    use rustix::process::{Signal, WaitId, WaitIdOptions, waitid};
    let options = WaitIdOptions::STOPPED | WaitIdOptions::NOHANG;
    let status = group(child).map(|check| waitid(WaitId::Pid(check), options));
    let signal = status.and_then(|status| status.ok()??.stopping_signal());
    signal.is_some_and(|signal| {
        [Signal::TTIN, Signal::TTOU]
            .map(Signal::as_raw)
            .contains(&signal)
    })
}

/// Whether the check ended because it did something it cannot: a crash says something about the
/// files. Any other signal comes from outside, from a person or a machine that is short of memory.
#[cfg(unix)]
pub(crate) fn crashed(status: ExitStatus) -> bool {
    use rustix::process::Signal;
    use std::os::unix::process::ExitStatusExt;
    let crashes = [
        Signal::SEGV,
        Signal::ABORT,
        Signal::BUS,
        Signal::ILL,
        Signal::FPE,
        Signal::TRAP,
        Signal::SYS,
    ];
    let signal = status.signal();
    signal.is_some_and(|signal| crashes.map(Signal::as_raw).contains(&signal))
}
#[cfg(not(unix))]
pub(crate) fn crashed(_: ExitStatus) -> bool {
    false
}

/// Whether a check that ended like this says anything about the files. It does not when it could not
/// be run or find a command, was ended by a signal that is no crash, or wanted to ask something. When
/// such a signal ended a command of the check, the shell makes one of the higher numbers of it.
pub(crate) fn answered(exit: Option<i32>, crashed: bool, asked: bool) -> bool {
    let none = matches!(exit, None | Some(126 | 127 | 129..=131 | 137 | 143));
    crashed || !(asked || none)
}

/// The process group of the check, which has the number of the shell.
#[cfg(unix)]
fn group(child: &Child) -> Option<rustix::process::Pid> {
    let id = i32::try_from(child.id()).ok()?;
    rustix::process::Pid::from_raw(id)
}

/// End the check's process group and what carries its mark: ask first when there is time for it,
/// then kill.
#[cfg(unix)]
fn end(child: &mut Child, mark: &Mark, grace: Duration) {
    use rustix::{
        io::Errno,
        process::{Signal, kill_process_group, test_kill_process_group},
    };
    let Some(group) = group(child) else {
        return;
    };
    for (signal, wait) in [(Signal::TERM, grace), (Signal::KILL, GRACE)] {
        if signal == Signal::TERM && wait.is_zero() {
            continue;
        }
        let _ = kill_process_group(group, signal);
        // One that stands still sees the signal when it goes on.
        let _ = kill_process_group(group, Signal::CONT);
        mark.signal(signal == Signal::KILL);
        let until = Instant::now() + wait;
        loop {
            // A child nobody waited for keeps its group alive.
            let _ = child.try_wait();
            let is_gone = test_kill_process_group(group) == Err(Errno::SRCH);
            // What was just started had no signal yet.
            if is_gone && !mark.signal(signal == Signal::KILL) {
                return;
            }
            if Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(not(unix))]
fn shell(command: &str) -> Command {
    let mut shell = Command::new("cmd");
    shell.arg("/C").arg(command);
    shell
}

#[cfg(not(unix))]
fn asks(_child: &Child) -> bool {
    false
}

#[cfg(not(unix))]
fn end(child: &mut Child, _mark: &Mark, _grace: Duration) {
    let _ = child.kill();
    let _ = child.wait();
}
