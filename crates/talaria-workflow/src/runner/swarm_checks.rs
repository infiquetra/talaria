//! Running the checks of a swarm on its joined work: commands that a person approved, on code that
//! agents wrote.
//!
//! One folder stays for the quick check. What Git ignores is left there, so a build goes on from
//! the one before it. An old build can make a check fail, and can hide that it fails. So that
//! folder may only say that the swarm goes on; whatever counts for more is asked in a new one.

use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use tokio_util::sync::CancellationToken;

use crate::{
    join::check::{self, Ended},
    runner::files::private_dir,
    swarm::land::{Check, Failure, Kind, Landing, Running, Tell},
    untrusted_file::in_the_way,
    worktree::{CheckFolder, Unchanged},
};

/// How much of the end of a log goes into the journal, for whoever has to mend the work.
const TAIL: u64 = 4_000;
/// The file with the name of the folder that stays.
const KEPT: &str = "kept";

/// How one run of a check ended.
#[derive(Debug)]
pub(crate) enum Ran {
    Passed,
    Failed(Failure),
    /// It says nothing about the files. The text goes on behind the name of the check.
    Nothing(String),
}

/// The folder that a check runs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum In {
    /// The one that stays, or a new one if there is none.
    Kept,
    New,
}

pub(crate) struct Checks<'a> {
    repo: PathBuf,
    run_dir: PathBuf,
    /// A real path.
    place: PathBuf,
    lock: File,
    check: &'a Check,
    /// The number of the swarm and of the landing in it.
    landing: (u32, u32),
    /// The folder in which the check passed last, and on which commit.
    good: Option<(String, String)>,
    pub runs: u32,
    pub took: Duration,
    /// Why a check did not run in its usual folder.
    pub note: Option<String>,
    stop: &'a CancellationToken,
    /// Is told of each run that begins.
    running: Tell<'a>,
}

impl<'a> Checks<'a> {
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
        let place = fs::canonicalize(run_dir).map_err(cannot)?.join("checks");
        is_own(&place)?;
        private_dir(&place).map_err(cannot)?;
        let mut options = OpenOptions::new();
        let options = options.read(true).write(true).create(true).truncate(false);
        let lock = options.open(place.join("lock")).map_err(cannot)?;
        // Until this landing has ended nobody knows what is in the folder.
        let kept = fs::read_to_string(place.join(KEPT)).ok();
        let kept = kept.filter(|_| check.kind == Kind::Quick);
        let _ = fs::remove_file(place.join(KEPT));
        Ok(Self {
            repo: repo.into(),
            run_dir: run_dir.into(),
            lock,
            check,
            good: kept.map(|name| (name, String::new())),
            runs: 0,
            took: Duration::ZERO,
            note: None,
            stop,
            place,
            running,
            landing: (landing.swarm, landing.nth),
        })
    }

    /// The folder in which the check passed on `tip` is the one that stays.
    pub fn end(&self, tip: &str) {
        let Some((name, at)) = &self.good else {
            return;
        };
        if self.check.kind == Kind::Quick && at == tip && is_own(&self.place).is_ok() {
            // Without it the next check begins in a new folder.
            let _ = fs::write(self.place.join(KEPT), name);
        }
    }

    /// Run the check on the files of this commit, once more if something outside ended it. The
    /// answer comes with whether the folder was new.
    pub fn run(&mut self, commit: &str, place: In) -> Result<(Ran, bool), String> {
        let first = self.run_once(commit, place)?;
        match first {
            (Ran::Nothing(_), _, true) => {
                let (ran, is_new, _) = self.run_once(commit, In::New)?;
                Ok((ran, is_new))
            }
            (ran, is_new, _) => Ok((ran, is_new)),
        }
    }

    /// The last of the three is whether it is worth another try.
    fn run_once(&mut self, commit: &str, place: In) -> Result<(Ran, bool, bool), String> {
        let told = |why: Unchanged| match why {
            Unchanged::InTheWay(found) => found.to_string(),
            Unchanged::Failed(why) => why,
        };
        is_own(&self.place)?;
        let good = self.good.as_ref().map(|(name, _)| name.clone());
        let is_first = |name: &String| name.starts_with("quick");
        let name = match (self.check.kind, place, good) {
            (Kind::All, ..) => "all".into(),
            (Kind::Quick, In::Kept, Some(name)) => name,
            // The good one may still be the one that stays.
            (Kind::Quick, In::New, Some(name)) if is_first(&name) => "fresh".into(),
            (Kind::Quick, ..) => "quick".into(),
        };
        let mut folder = CheckFolder::new(&self.repo, &self.place, &name, &self.lock);
        let is_new = match place {
            In::Kept if self.good.is_some() => {
                // If it fails there now, nothing that is left there counts any more.
                self.good = None;
                folder.move_to(commit)
            }
            In::Kept | In::New => folder.make(commit).map(|()| true),
        }
        .map_err(told)?;
        self.note = (folder.note().map(str::to_owned)).or(self.note.take());
        self.runs += 1;
        let (swarm, nth) = self.landing;
        let log = self.place.join(format!("{swarm}-{nth}-{}.log", self.runs));
        let shown = format!("checks/{swarm}-{nth}-{}.log", self.runs);
        (self.running)(Running {
            nth,
            run: self.runs,
            command: self.check.command.clone(),
            log: shown.clone(),
            usual_ms: self.check.usual_ms,
        });
        let note = folder.group_note()?;
        let began = Instant::now();
        let ended = check::run(
            &self.check.command,
            folder.path(),
            &log,
            folder.held(),
            folder.mark(),
            self.stop,
            |group| note.write(group),
        )?;
        self.took = began.elapsed();
        folder.let_go();
        if self.check.kind == Kind::All {
            // It is only for this one. A folder that cannot go is made anew the next time.
            let _ = folder.remove();
        }
        let (status, is_asking) = match ended {
            Ended::Stopped => return Err("stopped".into()),
            Ended::Asking => (None, true),
            Ended::Itself(status) => (Some(status), false),
        };
        if status.is_some_and(|status| status.success()) {
            let name = folder.path().file_name().unwrap_or_default();
            self.good = Some((name.to_string_lossy().into_owned(), commit.to_owned()));
            return Ok((Ran::Passed, is_new, false));
        }
        let exit = status.and_then(|status| status.code());
        let has_crashed = status.is_some_and(check::crashed);
        let log = self.run_dir.join(&shown);
        let (how, is_from_outside) = match exit {
            _ if is_asking => (
                "wanted to ask something on the terminal, and nobody is there".into(),
                false,
            ),
            Some(code @ (126 | 127)) => (
                format!("could not find or run a command (exit code {code})"),
                false,
            ),
            Some(code) => (format!("was ended from outside (exit code {code})"), true),
            None => ("was ended from outside".into(), true),
        };
        let has_answered = check::answered(exit, has_crashed, is_asking);
        // It could run before in this swarm, so it is the work that keeps it from that.
        if has_answered || (self.check.has_answered && !is_from_outside) {
            let mut tail = tail(&log).unwrap_or_default();
            if is_asking {
                tail.push_str("\n(it ");
                tail.push_str(&how);
                tail.push(')');
            }
            let failure = Failure {
                exit,
                log: shown,
                tail,
            };
            return Ok((Ran::Failed(failure), is_new, false));
        }
        let why = format!("{how}; what it printed is in {}", log.display());
        Ok((Ran::Nothing(why), is_new, is_from_outside))
    }
}

/// A check can put a link to anywhere in the place of the folder with all of this.
fn is_own(place: &Path) -> Result<(), String> {
    match in_the_way(place, true) {
        Ok(None) => Ok(()),
        Ok(Some(found)) => Err(found.to_string()),
        Err(e) => Err(format!("cannot look at {}: {e}", place.display())),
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
