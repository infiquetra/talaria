//! Private, atomic persistence for saved model choices.

use std::fs::{self, DirBuilder, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

use talaria_core::models::{SavedChange, SavedModels};

/// How often, and how far apart, a writer asks for the lock while the saved file stays as it
/// is. Another client's save starts the count again, because the lock is then in use, not stuck.
const LOCK_TRIES: u32 = 100;
const LOCK_PAUSE: Duration = Duration::from_millis(20);

/// Storage operations for the domain's saved model choices.
pub trait SavedModelsFile {
    fn read(path: &Path) -> Result<Self, String>
    where
        Self: Sized;

    /// Replace the whole file with these choices.
    fn write(&self, path: &Path) -> Result<(), String>;

    /// Replay changes onto the file's latest contents and return what the file now holds.
    /// Every client changes the file this way, under one lock, so a client that read the file
    /// earlier never writes its older copy over what another client saved since.
    fn update(path: &Path, changes: &[SavedChange]) -> Result<Self, String>
    where
        Self: Sized;
}

impl SavedModelsFile for SavedModels {
    fn read(path: &Path) -> Result<Self, String> {
        match fs::read_to_string(path) {
            Ok(text) => Self::from_json(&text),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::empty()),
            Err(error) => Err(file_error("read the file", &error)),
        }
    }

    fn write(&self, path: &Path) -> Result<(), String> {
        let parent = settings_folder(path)?;
        let _lock = writer_lock(path, parent)?;
        // A corrupt file must remain available for its owner to repair.
        Self::read(path)?;
        replace(self, path, parent)
    }

    fn update(path: &Path, changes: &[SavedChange]) -> Result<Self, String> {
        let parent = settings_folder(path)?;
        let _lock = writer_lock(path, parent)?;
        // A corrupt file is refused here too, so it stays available for its owner to repair.
        let mut latest = Self::read(path)?;
        let mut changed = false;
        for change in changes {
            changed |= latest.apply(change);
        }
        if changed {
            replace(&latest, path, parent)?;
        }
        Ok(latest)
    }
}

/// The folder that holds the file, created private when it is missing.
fn settings_folder(path: &Path) -> Result<&Path, String> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut directory = DirBuilder::new();
    directory.recursive(true);
    #[cfg(unix)]
    directory.mode(0o700);
    directory
        .create(parent)
        .map_err(|error| file_error("create the settings folder", &error))?;
    Ok(parent)
}

/// Hold the lock every writer takes before it reads the file it is about to replace. The lock
/// is on a file of its own, because the saved file itself is replaced by each write. It is
/// released when the returned file closes, including when the process dies.
fn writer_lock(path: &Path, parent: &Path) -> Result<File, String> {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    options.mode(0o600);
    let file = options
        .open(parent.join(format!(".{name}.lock")))
        .map_err(|error| file_error("open the lock file", &error))?;
    let last_save = || fs::metadata(path).and_then(|saved| saved.modified()).ok();
    let mut seen = last_save();
    let mut tries = 0;
    while tries < LOCK_TRIES {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => {
                thread::sleep(LOCK_PAUSE);
                let now = last_save();
                tries = if now == seen { tries + 1 } else { 0 };
                seen = now;
            }
            // A file system without locks still gets the atomic replacement below.
            Err(TryLockError::Error(error)) if error.kind() == io::ErrorKind::Unsupported => {
                return Ok(file);
            }
            Err(TryLockError::Error(error)) => return Err(file_error("lock the file", &error)),
        }
    }
    Err(notice("another Talaria is still writing it"))
}

/// Replace the file atomically with these choices.
fn replace(saved: &SavedModels, path: &Path, parent: &Path) -> Result<(), String> {
    let text = saved
        .to_json()
        .map_err(|_| notice("could not encode the saved choices"))?;
    let (temporary, mut file) = temporary_file(parent)?;
    let result = (|| {
        file.write_all(text.as_bytes())
            .map_err(|error| file_error("write the temporary file", &error))?;
        file.sync_all()
            .map_err(|error| file_error("sync the temporary file", &error))?;
        // Check again before replacement in case a writer without the lock changed the file.
        SavedModels::read(path)?;
        fs::rename(&temporary, path)
            .map_err(|error| file_error("replace the saved choices", &error))?;
        File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| file_error("sync the settings folder", &error))
    })();
    drop(file);
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn temporary_file(parent: &Path) -> Result<(PathBuf, File), String> {
    for _ in 0..8 {
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| notice("could not name the temporary file"))?;
        let name = format!(".models-{:032x}.tmp", u128::from_be_bytes(bytes));
        let path = parent.join(name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(file_error("create the temporary file", &error)),
        }
    }
    Err(notice("could not create a unique temporary file"))
}

fn file_error(action: &str, error: &io::Error) -> String {
    notice(&format!("could not {action}: {}", error.kind()))
}

fn notice(reason: &str) -> String {
    format!(
        "~/.talaria/models.json could not be read ({reason}); favourites and saved defaults are off until it is fixed or removed."
    )
}
