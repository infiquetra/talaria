//! The record of one join: a line for each finished step, in the order the steps come.
//!
//! The lines alone say what comes next, so a join that was killed goes on behind the last one.

use super::pieces::{JoinRequest, Place, SetAside};
use crate::{
    runner::files::sync_dir,
    untrusted_file::{open_own, open_read_only},
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
};

pub(super) const FILE: &str = "join.jsonl";
const VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub(super) enum Line {
    /// Always the first line. `at` is in seconds since 1970 and dates the merge commits.
    Started {
        v: u32,
        at: u64,
        request: JoinRequest,
    },
    /// The merge commits this made. There is none when the work was in already.
    Landed {
        piece: String,
        merges: Vec<String>,
    },
    SetAside {
        piece: String,
        why: SetAside,
    },
    /// The process group of the check. It can still run after Talaria was killed.
    CheckStarted {
        process: u32,
    },
    CheckFinished(CheckEnd),
    Published,
}

/// How the check ended. `exit` is its exit code, and there is none when a signal ended it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct CheckEnd {
    pub passed: bool,
    pub exit: Option<i32>,
    /// Whether it was ended because it wanted to ask something on the terminal.
    #[serde(default)]
    pub asked: bool,
}

/// The step that comes next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Next {
    Merge(usize),
    Check,
    Publish,
    Nothing,
}

/// What the lines of a record add up to.
#[derive(Debug)]
pub(super) struct State {
    pub request: JoinRequest,
    pub at: u64,
    /// The commit the join has come to.
    pub commit: String,
    /// Each piece that is done, with its merge commits.
    pub pieces: Vec<(Place, Vec<String>)>,
    pub check_process: Option<u32>,
    pub check: Option<CheckEnd>,
    pub published: bool,
}

impl State {
    fn new(at: u64, request: JoinRequest) -> Self {
        Self {
            commit: request.start.clone(),
            request,
            at,
            pieces: Vec::new(),
            check_process: None,
            check: None,
            published: false,
        }
    }

    pub fn next(&self) -> Next {
        let landed = || self.pieces.iter().any(|(place, _)| *place == Place::Landed);
        if self.pieces.len() < self.request.pieces.len() {
            Next::Merge(self.pieces.len())
        } else if !landed() || self.published {
            Next::Nothing
        } else {
            match (&self.request.check, self.check) {
                (Some(_), None) => Next::Check,
                (Some(_), Some(check)) if !check.passed => Next::Nothing,
                _ if self.request.branch.is_empty() => Next::Nothing,
                _ => Next::Publish,
            }
        }
    }

    /// Take a line in, when it is of the step that comes next.
    fn add(&mut self, line: Line) -> Result<(), String> {
        match (self.next(), line) {
            (Next::Merge(at), Line::Landed { piece, merges })
                if piece == self.request.pieces[at].name =>
            {
                if let Some(last) = merges.last() {
                    self.commit.clone_from(last);
                }
                self.pieces.push((Place::Landed, merges));
            }
            (Next::Merge(at), Line::SetAside { piece, why })
                if piece == self.request.pieces[at].name =>
            {
                self.pieces.push((Place::SetAside(why), Vec::new()));
            }
            (Next::Check, Line::CheckStarted { process }) => self.check_process = Some(process),
            (Next::Check, Line::CheckFinished(check)) => self.check = Some(check),
            (Next::Publish, Line::Published) => self.published = true,
            (_, line) => return Err(format!("{line:?} does not follow here")),
        }
        Ok(())
    }
}

/// Read the record in `folder`. There is `None` before its first line is whole. The number is the
/// length of the whole lines: a kill can leave a torn one behind them.
pub(super) fn read(folder: &Path) -> Result<Option<(State, u64)>, String> {
    let path = folder.join(FILE);
    let mut bytes = Vec::new();
    match open_read_only(&path).and_then(|mut file| file.read_to_end(&mut bytes)) {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    }
    let mut state: Option<State> = None;
    let mut length = 0;
    let whole = bytes.split_inclusive(|&b| b == b'\n');
    for (number, text) in whole.filter(|text| text.ends_with(b"\n")).enumerate() {
        let wrong = |why: String| format!("{} line {}: {why}", path.display(), number + 1);
        let line: Line = serde_json::from_slice(text).map_err(|e| wrong(e.to_string()))?;
        match (&mut state, line) {
            (None, Line::Started { v, at, request }) if v == VERSION => {
                state = Some(State::new(at, request));
            }
            (None, Line::Started { v, .. }) => {
                return Err(wrong(format!("version {v} is of a newer Talaria")));
            }
            (None, line) => return Err(wrong(format!("a record cannot start with {line:?}"))),
            (Some(state), line) => state.add(line).map_err(wrong)?,
        }
        length += text.len() as u64;
    }
    Ok(state.map(|state| (state, length)))
}

/// A record that is written to. Its owner holds the join's lock.
pub(super) struct Record {
    file: File,
    pub state: State,
}

impl Record {
    /// Go on with what [`read`] found, or start one for `request`.
    pub fn open(
        folder: &Path,
        found: Option<(State, u64)>,
        request: &JoinRequest,
        now: u64,
    ) -> io::Result<Self> {
        let length = found.as_ref().map_or(0, |(_, length)| *length);
        let file = open_own(
            &folder.join(FILE),
            OpenOptions::new().create(true).append(true),
        )?;
        file.set_len(length)?;
        if let Some((state, _)) = found {
            return Ok(Self { file, state });
        }
        let mut record = Self {
            file,
            state: State::new(now, request.clone()),
        };
        record.write(&Line::Started {
            v: VERSION,
            at: now,
            request: request.clone(),
        })?;
        sync_dir(folder)?;
        Ok(record)
    }

    fn write(&mut self, line: &Line) -> io::Result<()> {
        let mut text = serde_json::to_vec(line)?;
        text.push(b'\n');
        self.file.write_all(&text)?;
        self.file.sync_all()
    }

    /// Note a step that is done.
    pub fn add(&mut self, line: Line) -> Result<(), String> {
        self.write(&line)
            .map_err(|e| format!("cannot write the join's record: {e}"))?;
        self.state.add(line)
    }
}
