//! A create-new, durable channel from viewers to the detached runner.

use crate::journal::{JournalReader, Kept, RunDir, kept_keys};
use crate::runner::RunnerServices;
use crate::swarm::{added::NewModel, limits::Limits, notes::Reader};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

/// More than any control request holds. A larger file is not one.
const REQUEST_LIMIT: u64 = 4096;

#[derive(Clone, Debug, PartialEq)]
pub enum ControlRequest {
    Pause,
    Resume,
    Stop,
    Restart {
        key: String,
    },
    /// What the person tells the swarm of the run.
    Note {
        to: Reader,
        text: String,
    },
    /// Raise the limits of the swarm of the run, as they were approved.
    Raise {
        to: Limits,
        revision: String,
    },
    /// Say what it would mean to move this piece to this step. It writes nothing.
    OfferShift {
        piece: String,
        step: usize,
    },
    /// Move this piece to this step, as it was approved.
    Shift {
        piece: String,
        step: usize,
        revision: String,
    },
    /// Say which models there are. It writes nothing.
    ListModels,
    /// Say what it would mean to let a role use this model. It writes nothing.
    OfferModel(NewModel),
    /// Let a role use this model, as it was approved.
    AddModel {
        new: NewModel,
        revision: String,
    },
    /// End this piece of the swarm of the run.
    StopPiece {
        piece: String,
    },
    /// A note that the view is about to stop this agent's turn; `restart` when the stop starts
    /// a restart.
    AgentStop {
        key: String,
        restart: bool,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ControlId(pub u64);
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ControlOutcome {
    /// What the person is asked before it is done.
    Offered(Box<crate::runner::ShiftOffer>),
    /// The models that Hermes offers.
    Models(Vec<crate::runner::KnownModel>),
    /// What the person is asked before a role gets a model.
    ModelOffered(Box<crate::runner::ModelOffer>),
    Published,
    AlreadyRequested,
    Removed,
    /// A note is in the folder of the run, under this id.
    Left {
        id: String,
    },
    Refused {
        reason: String,
    },
    /// A swarm depends on how this agent ended, so it is not restarted. The view does not stop
    /// its turn for the restart either, unlike after a [`Self::Refused`] note of a stop.
    Kept {
        reason: String,
    },
}
#[derive(Debug, thiserror::Error)]
pub enum ControlError {
    #[error("already requested")]
    AlreadyRequested,
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("invalid agent key: {0}")]
    BadKey(String),
    /// The run's control folder, or a request in it, is a link or another kind of file. A
    /// write or a removal through it could land outside the run, so nothing was done.
    #[error("{0}")]
    NotInRun(String),
}
/// What the pause request file of a run says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PauseFile {
    /// No request is there.
    Absent,
    /// A request the runner honours.
    Requested(PendingRequest),
    /// A file is there that the runner does not read as a pause, and why not.
    Invalid(String),
    /// The file could not be read, and why, so what it holds is not known.
    Unreadable(String),
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingRequest {
    pub v: u32,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    pub at_ms: i64,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PendingControls {
    pub pause: Option<PendingRequest>,
    pub stop: Option<PendingRequest>,
    pub restarts: Vec<PendingRequest>,
    pub warnings: Vec<String>,
}
/// The refusal of a restart of `key`, when a swarm depends on how that agent ended. Only a run
/// with a board has a swarm, so the journal of any other run is not read.
fn kept_by_swarm(run_dir: &Path, key: &str) -> Option<ControlOutcome> {
    if !run_dir.join(crate::swarm::board::FILE).exists() {
        return None;
    }
    let kept = JournalReader::read_from(&run_dir.join("journal.jsonl"), 0)
        .and_then(|(records, _)| kept_keys(run_dir, &records))
        .ok()?;
    kept.get(key).map(|kept| ControlOutcome::Kept {
        reason: Kept::why(*kept).into(),
    })
}
pub struct RunControl;
impl RunControl {
    pub fn request_pause(dir: &RunDir, at_ms: i64) -> Result<ControlOutcome, ControlError> {
        Self::request_pause_in(dir.path(), at_ms)
    }
    /// [`Self::request_pause`] by folder, for a run that is still starting and may have no
    /// manifest to open yet.
    pub fn request_pause_in(run_dir: &Path, at_ms: i64) -> Result<ControlOutcome, ControlError> {
        publish(run_dir, "pause", None, at_ms)
    }
    /// What it would mean to move a piece of the swarm of the run.
    pub fn offer_shift(dir: &RunDir, piece: &str, step: usize) -> ControlOutcome {
        match crate::runner::offer_shift(dir.path(), piece, step) {
            Ok(offer) => ControlOutcome::Offered(Box::new(offer)),
            Err(error) => ControlOutcome::Refused {
                reason: error.to_string(),
            },
        }
    }
    /// Move a piece of the swarm of the run to another step.
    pub fn shift(dir: &RunDir, piece: &str, step: usize, approved: &str) -> ControlOutcome {
        match crate::runner::shift_piece(dir.path(), piece, step, approved) {
            Ok(left) => ControlOutcome::Left {
                id: left.id().to_owned(),
            },
            Err(error) => ControlOutcome::Refused {
                reason: error.to_string(),
            },
        }
    }
    /// Raise the limits of the swarm of the run.
    pub fn raise(dir: &RunDir, to: Limits, approved: &str) -> ControlOutcome {
        match crate::runner::raise_in(dir.path(), to, approved) {
            Ok(left) => ControlOutcome::Left {
                id: left.id().to_owned(),
            },
            Err(error) => ControlOutcome::Refused {
                reason: error.to_string(),
            },
        }
    }
    /// What is about the models of the swarm of the run. All of it asks Hermes first, so it takes
    /// longer than the others.
    pub async fn models(dir: &RunDir, request: &ControlRequest) -> ControlOutcome {
        match crate::runner::services_for(dir.path()) {
            Ok(services) => Self::models_with(&services, dir, request).await,
            Err(error) => ControlOutcome::Refused {
                reason: error.to_string(),
            },
        }
    }
    pub async fn models_with(
        services: &RunnerServices,
        dir: &RunDir,
        request: &ControlRequest,
    ) -> ControlOutcome {
        use crate::runner::{add_model, list_models, offer_model};
        let run = dir.path();
        let done = match request {
            ControlRequest::OfferModel(new) => (offer_model(services, run, new).await)
                .map(|offer| ControlOutcome::ModelOffered(Box::new(offer))),
            ControlRequest::AddModel { new, revision } => {
                let left = add_model(services, run, new, revision).await;
                left.map(|left| ControlOutcome::Left {
                    id: left.id().to_owned(),
                })
            }
            _ => list_models(services, run).await.map(ControlOutcome::Models),
        };
        done.unwrap_or_else(|error| ControlOutcome::Refused {
            reason: error.to_string(),
        })
    }
    /// Stop a piece of the swarm of the run.
    pub fn stop_piece(dir: &RunDir, piece: &str) -> ControlOutcome {
        match crate::runner::stop_piece(dir.path(), piece) {
            Ok(left) => ControlOutcome::Left {
                id: left.id().to_owned(),
            },
            Err(error) => ControlOutcome::Refused {
                reason: error.to_string(),
            },
        }
    }
    /// Leave a note for the swarm of the run.
    pub fn leave_note(dir: &RunDir, to: Reader, text: &str) -> ControlOutcome {
        match crate::runner::leave_note_in(dir.path(), &String::from(to), text) {
            Ok(left) => ControlOutcome::Left { id: left.note.id },
            Err(error) => ControlOutcome::Refused {
                reason: error.to_string(),
            },
        }
    }
    pub fn request_stop(dir: &RunDir, at_ms: i64) -> Result<ControlOutcome, ControlError> {
        publish(dir.path(), "stop", None, at_ms)
    }
    pub fn request_restart(
        dir: &RunDir,
        key: &str,
        at_ms: i64,
    ) -> Result<ControlOutcome, ControlError> {
        if !valid_key(key) {
            return Err(ControlError::BadKey(key.into()));
        }
        if let Some(refused) = kept_by_swarm(dir.path(), key) {
            return Ok(refused);
        }
        publish(dir.path(), "restart", Some(key), at_ms)
    }
    /// Note that the view is about to stop `key`'s running turn; `restart` when the stop is
    /// the first step of a restart. The runner names the view as the stop's source. A restart
    /// that would be refused is refused here, before the turn is stopped for it.
    pub fn note_agent_stop(
        dir: &RunDir,
        key: &str,
        restart: bool,
        at_ms: i64,
    ) -> Result<ControlOutcome, ControlError> {
        if !valid_key(key) {
            return Err(ControlError::BadKey(key.into()));
        }
        if restart && let Some(refused) = kept_by_swarm(dir.path(), key) {
            return Ok(refused);
        }
        dir.note_agent_stop(key, restart, at_ms)
            .map_err(|e| ControlError::Io(io::Error::other(e.to_string())))?;
        Ok(ControlOutcome::Published)
    }
    pub fn request_resume(dir: &RunDir) -> Result<ControlOutcome, ControlError> {
        Self::clear_pause_in(dir.path()).map(|_| ControlOutcome::Removed)
    }
    /// Remove the pause request of the run in `run_dir`, whatever the file holds. True when a
    /// file was there to remove.
    pub fn clear_pause_in(run_dir: &Path) -> Result<bool, ControlError> {
        match control_folder(run_dir, false)? {
            Some(folder) => remove_request(&folder, "pause.json"),
            None => Ok(false),
        }
    }
    /// Whether the run in `run_dir` has a pause request its runner honours. A file the runner
    /// would report as invalid is not one.
    pub fn pause_requested(run_dir: &Path) -> bool {
        matches!(Self::pause_file(run_dir), PauseFile::Requested(_))
    }
    /// Read the run's pause request and nothing else in its control folder. Only a regular
    /// file of a request's size inside the run's own control folder is read, so an odd entry
    /// there can neither hold the reader up nor point it at another file.
    pub fn pause_file(run_dir: &Path) -> PauseFile {
        let folder = match control_folder(run_dir, false) {
            Ok(Some(folder)) => folder,
            Ok(None) => return PauseFile::Absent,
            Err(e) => return PauseFile::Unreadable(e.to_string()),
        };
        let bytes = match read_request(&folder.join("pause.json")) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return PauseFile::Absent,
            Err(reason) => return PauseFile::Unreadable(format!("pause.json: {reason}")),
        };
        match parse_request(&bytes) {
            Ok(request) if request.kind == "pause" && request.key.is_none() => {
                PauseFile::Requested(request)
            }
            Ok(_) => PauseFile::Invalid("invalid control request".into()),
            Err(reason) => PauseFile::Invalid(reason),
        }
    }
    pub fn pending(dir: &RunDir) -> PendingControls {
        Self::pending_in(dir.path())
    }
    /// [`Self::pending`] by folder.
    pub fn pending_in(run_dir: &Path) -> PendingControls {
        let mut pending = PendingControls::default();
        // The pause is read the one way every reader of it uses, so the runner, its admission
        // gate and a listing agree about what the file says.
        match Self::pause_file(run_dir) {
            PauseFile::Requested(request) => pending.pause = Some(request),
            PauseFile::Absent => {}
            PauseFile::Invalid(reason) | PauseFile::Unreadable(reason) => {
                pending.warnings.push(reason)
            }
        }
        let entries = match fs::read_dir(run_dir.join("control")) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return pending,
            Err(e) => {
                pending
                    .warnings
                    .push(format!("cannot read controls: {}", e.kind()));
                return pending;
            }
        };
        for entry in entries {
            let result = (|| -> Result<(), String> {
                let entry = entry.map_err(|e| e.to_string())?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.ends_with(".json") || name == "pause.json" {
                    return Ok(());
                }
                let Some(bytes) = read_request(&entry.path())? else {
                    return Ok(());
                };
                let request = parse_request(&bytes)?;
                match (name.as_str(), request.kind.as_str(), request.key.as_deref()) {
                    ("stop.json", "stop", None) => pending.stop = Some(request),
                    (_, "restart", Some(key))
                        if valid_key(key) && name == format!("restart-{key}.json") =>
                    {
                        pending.restarts.push(request)
                    }
                    // A note about a stop the view or the runner sent; the runner reads it.
                    (_, kind, Some(key))
                        if crate::journal::STOP_NOTE_KINDS.contains(&kind)
                            && valid_key(key)
                            && name == crate::journal::agent_stop_name(key) => {}
                    _ => return Err("invalid control request".into()),
                }
                Ok(())
            })();
            if let Err(reason) = result {
                pending.warnings.push(reason);
            }
        }
        pending.restarts.sort_by(|a, b| a.key.cmp(&b.key));
        pending
    }
}
fn valid_key(key: &str) -> bool {
    key.len() == 32
        && key
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn parse_request(bytes: &[u8]) -> Result<PendingRequest, String> {
    let request: PendingRequest = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if request.v != 1 {
        return Err("unsupported control version".into());
    }
    Ok(request)
}
/// The bytes of the control request at `path`, or `None` when nothing is there. Only a regular
/// file of a request's size is read: a link is not followed and a named pipe is not waited on.
fn read_request(path: &Path) -> Result<Option<Vec<u8>>, String> {
    const NOT_A_FILE: &str = "not a regular file";
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => {}
        Ok(_) => return Err(NOT_A_FILE.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    }
    let file = match crate::untrusted_file::open_read_only(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    // The file that was opened is judged, not the name that was looked at a moment before.
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err(NOT_A_FILE.into());
    }
    let mut bytes = Vec::new();
    file.take(REQUEST_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > REQUEST_LIMIT {
        return Err("larger than a control request".into());
    }
    Ok(Some(bytes))
}
/// The control folder of the run in `run_dir`, which has to be a folder of the run itself: a
/// link there would send a request, or its removal, to wherever the link points. `None` when
/// the run has no control folder and `create` is not set.
fn control_folder(run_dir: &Path, create: bool) -> Result<Option<PathBuf>, ControlError> {
    // The run folder may be named through a link. What it holds may not be one.
    let run = match fs::canonicalize(run_dir) {
        Ok(run) => run,
        Err(e) if e.kind() == io::ErrorKind::NotFound && !create => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let folder = run.join("control");
    if create {
        match fs::create_dir(&folder) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    match fs::symlink_metadata(&folder) {
        Ok(meta) if meta.file_type().is_dir() => Ok(Some(folder)),
        Ok(_) => Err(not_in_run(&folder)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn not_in_run(path: &Path) -> ControlError {
    ControlError::NotInRun(format!(
        "{} is a link or another kind of file, not a part of the run folder itself, so Talaria leaves it alone",
        path.display()
    ))
}
/// Remove the request `name` from the verified control folder `folder`. True when an entry was
/// there to remove. A link is refused: it is left where it is, and so is what it points at.
#[cfg(unix)]
fn remove_request(folder: &Path, name: &str) -> Result<bool, ControlError> {
    use rustix::{
        fs::{AtFlags, FileType, Mode, OFlags},
        io::Errno,
    };
    // The folder is opened without following a link and the entry is removed through that
    // handle, so the removal stays in the folder that was checked even if a link takes the
    // folder's name in between.
    let dir = match rustix::fs::open(
        folder,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(dir) => dir,
        Err(e) if e == Errno::NOENT => return Ok(false),
        Err(e) if e == Errno::LOOP || e == Errno::NOTDIR => return Err(not_in_run(folder)),
        Err(e) => return Err(io::Error::from(e).into()),
    };
    match rustix::fs::statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) if FileType::from_raw_mode(stat.st_mode) == FileType::Symlink => {
            return Err(not_in_run(&folder.join(name)));
        }
        Ok(_) => {}
        Err(e) if e == Errno::NOENT => return Ok(false),
        Err(e) => return Err(io::Error::from(e).into()),
    }
    match rustix::fs::unlinkat(&dir, name, AtFlags::empty()) {
        Ok(()) => {}
        Err(e) if e == Errno::NOENT => return Ok(false),
        Err(e) => return Err(io::Error::from(e).into()),
    }
    rustix::fs::fsync(&dir).map_err(io::Error::from)?;
    Ok(true)
}
#[cfg(not(unix))]
fn remove_request(folder: &Path, name: &str) -> Result<bool, ControlError> {
    let path = folder.join(name);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_symlink() => return Err(not_in_run(&path)),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    }
    match fs::remove_file(&path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}
/// Make a change to a folder's entries durable. Only Unix opens a folder to do that; elsewhere
/// the open itself fails, which would report a change that was made as one that was not.
fn sync_dir(folder: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        fs::File::open(folder)?.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        let _ = folder;
    }
    Ok(())
}
fn publish(
    run_dir: &Path,
    kind: &str,
    key: Option<&str>,
    at_ms: i64,
) -> Result<ControlOutcome, ControlError> {
    let Some(folder) = control_folder(run_dir, true)? else {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "the run's control folder went away while a request was written",
        )
        .into());
    };
    let name = key.map_or_else(
        || format!("{kind}.json"),
        |key| format!("restart-{key}.json"),
    );
    let request = PendingRequest {
        v: 1,
        kind: kind.into(),
        key: key.map(str::to_owned),
        at_ms,
    };
    let bytes = serde_json::to_vec(&request).map_err(io::Error::other)?;
    let mut temp = tempfile::NamedTempFile::new_in(&folder)?;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    match fs::hard_link(temp.path(), folder.join(name)) {
        Ok(()) => {
            sync_dir(&folder)?;
            Ok(ControlOutcome::Published)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(ControlOutcome::AlreadyRequested),
        Err(e) => Err(e.into()),
    }
}
