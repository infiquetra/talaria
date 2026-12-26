//! Running the checks of a swarm on its joined work: commands that a person approved, on code that
//! agents wrote.
//!
//! The quick check runs after every landing, so it has a folder that stays. What Git ignores is left
//! there, and a build goes on from the one before it. The last check gets a new folder each time.

use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use tokio_util::sync::CancellationToken;

use crate::{
    join::check::{self, Ended},
    runner::files::private_dir,
    swarm::land::{Check, Failure, Kind, Landing, Running, Tell},
    worktree::{JoinFolder, Unchanged},
};

/// How much of the end of a log goes into the journal, for whoever has to mend the work.
const TAIL: u64 = 4_000;

/// How one run of a check ended.
pub(crate) enum Ran {
    Passed,
    Failed(Failure),
    /// It says nothing about the files. The text goes on behind the name of the check.
    Nothing(String),
}

pub(crate) struct Checks<'a> {
    repo: PathBuf,
    run_dir: PathBuf,
    place: PathBuf,
    lock: File,
    check: &'a Check,
    /// The number of the swarm and of the landing in it.
    landing: (u32, u32),
    pub runs: u32,
    pub took: Duration,
    stop: &'a CancellationToken,
    /// Is told of each run that begins.
    running: Tell<'a>,
}

impl<'a> Checks<'a> {
    /// Wait until no check of a runner that was killed is at work any more.
    pub fn begin(
        repo: &Path,
        run_dir: &Path,
        landing: &Landing,
        check: &'a Check,
        stop: &'a CancellationToken,
        running: Tell<'a>,
    ) -> Result<Self, String> {
        let place = run_dir.join("checks");
        let cannot = |e: std::io::Error| format!("cannot use {}: {e}", place.display());
        private_dir(&place).map_err(cannot)?;
        let mut options = OpenOptions::new();
        let options = options.read(true).write(true).create(true).truncate(false);
        let lock = options.open(place.join("lock")).map_err(cannot)?;
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(e)) => return Err(cannot(e)),
                Err(TryLockError::WouldBlock) if stop.is_cancelled() => {
                    return Err("stopped".into());
                }
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
        Ok(Self {
            repo: repo.into(),
            run_dir: run_dir.into(),
            lock,
            check,
            runs: 0,
            took: Duration::ZERO,
            stop,
            place,
            running,
            landing: (landing.swarm, landing.nth),
        })
    }

    /// Run the check on the files of this commit.
    pub fn run(&mut self, commit: &str) -> Result<Ran, String> {
        let told = |why: Unchanged| match why {
            Unchanged::InTheWay(found) => found.to_string(),
            Unchanged::Failed(why) => why,
        };
        let kind = match self.check.kind {
            Kind::Quick => "quick",
            Kind::All => "all",
        };
        let folder = JoinFolder::new(&self.repo, &self.place.join(kind), &self.lock, 0)?;
        match self.check.kind {
            Kind::Quick => folder.move_to(commit, &self.place.join("index")),
            Kind::All => folder.make(commit),
        }
        .map_err(told)?;
        self.runs += 1;
        let (swarm, nth) = self.landing;
        let log = self.place.join(format!("{swarm}-{nth}-{}.log", self.runs));
        let shown = log.strip_prefix(&self.run_dir).unwrap_or(&log);
        let shown = shown.to_string_lossy().into_owned();
        (self.running)(Running {
            nth,
            run: self.runs,
            command: self.check.command.clone(),
            log: shown.clone(),
            usual_ms: self.check.usual_ms,
        });
        let began = Instant::now();
        let ended = check::run(
            &self.check.command,
            folder.path(),
            &log,
            &self.lock,
            self.stop,
            |_| Ok(()),
        )?;
        self.took = began.elapsed();
        if self.check.kind == Kind::All {
            // It is only for this one. A folder that cannot go is made anew the next time.
            let _ = folder.remove();
        }
        let status = match ended {
            Ended::Stopped => return Err("stopped".into()),
            Ended::Asking => {
                return Ok(Ran::Nothing(
                    "wanted to ask something on the terminal, and nobody is there".into(),
                ));
            }
            Ended::Itself(status) => status,
        };
        if status.success() {
            return Ok(Ran::Passed);
        }
        if !check::answered(status.code(), check::crashed(status), false) {
            let how = status
                .code()
                .map_or("was ended from outside".into(), |code| match code {
                    126 | 127 => format!("could not find or run a command (exit code {code})"),
                    code => format!("was ended from outside (exit code {code})"),
                });
            return Ok(Ran::Nothing(format!(
                "{how}; what it printed is in {}",
                log.display()
            )));
        }
        Ok(Ran::Failed(Failure {
            exit: status.code(),
            log: shown,
            tail: tail(&log).unwrap_or_default(),
        }))
    }
}

/// The last lines of a file.
fn tail(log: &Path) -> std::io::Result<String> {
    let mut file = File::open(log)?;
    let from = file.metadata()?.len().saturating_sub(TAIL);
    file.seek(SeekFrom::Start(from))?;
    let mut end = Vec::new();
    file.take(TAIL).read_to_end(&mut end)?;
    let text = String::from_utf8_lossy(&end);
    let whole = match from {
        0 => &*text,
        // The first line can be half of one.
        _ => text.split_once('\n').map_or(&*text, |(_, rest)| rest),
    };
    Ok(whole.trim_end().to_owned())
}
