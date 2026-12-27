//! Leave a note for the swarm of a run, and see what became of it.

use super::runs::{FindError, find_run, runner_alive};
use crate::{
    journal::{JournalError, JournalReader, RunDir, notes},
    progress::{RunProgress, RunState, notes::Reading, swarm::Boards},
    swarm::{
        board,
        notes::{Note, Reader},
    },
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// A note that is in the folder of its run.
#[derive(Clone, Debug)]
pub struct Left {
    pub note: Note,
    pub run_dir: PathBuf,
    swarm: u32,
    /// Who reads it, and when.
    pub reading: Reading,
}

#[derive(Debug, thiserror::Error)]
pub enum NoteError {
    #[error("{0}")]
    Target(#[from] FindError),
    #[error("{0}")]
    Journal(#[from] JournalError),
    /// What was asked for cannot be a note.
    #[error("{0}")]
    Unusable(String),
    /// Nobody would read it, so it was not left.
    #[error("{0}")]
    Refused(String),
}

/// What became of a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Taken {
    /// The swarm has it.
    Yes,
    /// No runner is at work. The note stays there, and a resume takes it.
    NoRunner,
    /// The runner has not taken it yet, and will.
    NotYet,
    /// Nobody can read it, and why. It is not there any more.
    No(String),
}

/// Leave `text` for a member of the run's swarm.
pub fn leave_note(runs: &Path, target: &str, to: &str, text: &str) -> Result<Left, NoteError> {
    leave_note_in(&find_run(runs, target)?, to, text)
}

/// The same for the run in this folder.
pub fn leave_note_in(run_dir: &Path, to: &str, text: &str) -> Result<Left, NoteError> {
    let to = Reader::try_from(to.to_owned()).map_err(NoteError::Unusable)?;
    let dir = RunDir::open(run_dir)?;
    let (records, _) = JournalReader::read_from(&dir.path().join("journal.jsonl"), 0)?;
    let progress = RunProgress::from_records(dir.manifest(), &records);
    let (lines, _) = board::read_from(&dir.path().join(board::FILE), 0)?;
    let boards = Boards::read(&lines);
    let refused = |why: &str| NoteError::Refused(why.into());
    let board = boards.swarms.last();
    let board = board.ok_or_else(|| refused("The run has no swarm, so nobody can read a note."))?;
    let is_over = matches!(
        progress.run.state,
        RunState::Completed | RunState::CompletedWithFailures
    );
    if is_over {
        return Err(refused("The run is over, so nobody reads a note any more."));
    }
    let reading = board.reading(&to, &progress).map_err(NoteError::Refused)?;
    let note = notes::leave(dir.path(), board.number, to, text).map_err(NoteError::Unusable)?;
    Ok(Left {
        note,
        run_dir: dir.path().to_owned(),
        swarm: board.number,
        reading,
    })
}

impl Left {
    /// What the board says of it so far.
    fn found(&self) -> Result<Option<Taken>, JournalError> {
        let (lines, _) = board::read_from(&self.run_dir.join(board::FILE), 0)?;
        let boards = Boards::read(&lines);
        let Some(board) = boards.swarm(self.swarm) else {
            return Ok(None);
        };
        let mut notes = board.notes.iter();
        if let Some(noted) = notes.find(|noted| noted.note.id == self.note.id) {
            return Ok(Some(match &noted.refused {
                Some(why) => Taken::No(format!("Nobody reads it, because {why}.")),
                None => Taken::Yes,
            }));
        }
        let late = || Taken::No("The swarm ended before anybody took it.".into());
        Ok(board.ended.is_some().then(late))
    }

    /// Wait for at most `bound` until the swarm has it.
    pub fn wait(&self, bound: Duration) -> Result<Taken, JournalError> {
        let until = Instant::now() + bound;
        loop {
            match self.found()? {
                Some(Taken::No(why)) => {
                    notes::take_back(&self.run_dir, &self.note.id);
                    return Ok(Taken::No(why));
                }
                Some(taken) => return Ok(taken),
                None => {}
            }
            if !runner_alive(&self.run_dir).unwrap_or(true) {
                return Ok(Taken::NoRunner);
            }
            if Instant::now() >= until {
                return Ok(Taken::NotYet);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}
