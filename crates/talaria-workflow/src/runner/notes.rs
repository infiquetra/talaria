//! Leave a note for the swarm of a run, and see what became of it.

use super::runs::{FindError, find_run, runner_alive};
use crate::{
    journal::{JournalError, JournalReader, RunDir, wishes},
    progress::{
        RunProgress, RunState,
        notes::Reading,
        swarm::{Board, Boards},
    },
    swarm::{
        board,
        notes::{Note, Reader},
    },
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// A wish of the person that is in the folder of its run.
#[derive(Clone, Debug)]
pub(super) struct Wanted {
    pub id: String,
    pub run_dir: PathBuf,
    pub swarm: u32,
}

/// A note that is in the folder of its run.
#[derive(Clone, Debug)]
pub struct Left {
    pub note: Note,
    wanted: Wanted,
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

/// The run in this folder with its latest swarm, while something can still be wanted of it.
pub(super) fn open_board(run_dir: &Path) -> Result<(RunDir, Board, RunProgress), NoteError> {
    let opened = open_latest(run_dir)?;
    if is_over(&opened.2) {
        return Err(NoteError::Refused("The run is over.".into()));
    }
    Ok(opened)
}

pub(super) fn is_over(progress: &RunProgress) -> bool {
    matches!(
        progress.run.state,
        RunState::Completed | RunState::CompletedWithFailures
    )
}

/// The run in this folder with its latest swarm.
pub(super) fn open_latest(run_dir: &Path) -> Result<(RunDir, Board, RunProgress), NoteError> {
    let dir = RunDir::open(run_dir)?;
    let (records, _) = JournalReader::read_from(&dir.path().join("journal.jsonl"), 0)?;
    let progress = RunProgress::from_records(dir.manifest(), &records);
    let (lines, _) = board::read_from(&dir.path().join(board::FILE), 0)?;
    let refused = |why: &str| NoteError::Refused(why.into());
    let board = Boards::read(&lines).swarms.pop();
    let board = board.ok_or_else(|| refused("The run has no swarm."))?;
    Ok((dir, board, progress))
}

/// The same for the run in this folder.
pub fn leave_note_in(run_dir: &Path, to: &str, text: &str) -> Result<Left, NoteError> {
    let to = Reader::try_from(to.to_owned()).map_err(NoteError::Unusable)?;
    let (dir, board, progress) = open_board(run_dir)?;
    let reading = board.reading(&to, &progress).map_err(NoteError::Refused)?;
    let note = wishes::leave(dir.path(), board.number, to, text).map_err(NoteError::Unusable)?;
    Ok(Left {
        wanted: Wanted {
            id: note.id.clone(),
            run_dir: dir.path().to_owned(),
            swarm: board.number,
        },
        note,
        reading,
    })
}

impl Left {
    /// Wait for at most `bound` until the swarm has it.
    pub fn wait(&self, bound: Duration) -> Result<Taken, JournalError> {
        self.wanted.wait(bound)
    }
}

impl Wanted {
    pub fn board(&self) -> Result<Option<Board>, JournalError> {
        let (lines, _) = board::read_from(&self.run_dir.join(board::FILE), 0)?;
        let boards = Boards::read(&lines).swarms.into_iter();
        Ok(boards.into_iter().find(|board| board.number == self.swarm))
    }

    /// What the board says of it so far.
    fn found(&self) -> Result<Option<Taken>, JournalError> {
        let Some(board) = self.board()? else {
            return Ok(None);
        };
        let notes = board.notes.iter();
        let notes = notes.map(|noted| (&noted.note.id, &noted.refused, "Nobody reads it, because"));
        let stops = board.stops.iter();
        let stops = stops.map(|(stop, refused)| (&stop.id, refused, "Nothing is stopped, because"));
        let raises = board.raises.iter();
        let raises =
            raises.map(|(raise, refused)| (&raise.id, refused, "Nothing is raised, because"));
        let shifts = board.shifts.iter();
        let shifts =
            shifts.map(|(shift, refused)| (&shift.id, refused, "Nothing is moved, because"));
        let additions = board.additions.iter();
        let additions =
            additions.map(|(added, refused)| (&added.id, refused, "Nothing is added, because"));
        let mut wishes = (notes.chain(stops).chain(raises))
            .chain(shifts)
            .chain(additions);
        if let Some((_, refused, lead)) = wishes.find(|(id, ..)| **id == self.id) {
            return Ok(Some(match refused {
                Some(why) => Taken::No(format!("{lead} {why}.")),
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
                    wishes::take_back(&self.run_dir, &self.id);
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
