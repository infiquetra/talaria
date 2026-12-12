//! One immutable settings read for dispatch, recording and the interactive screen.

use std::fs::File;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use rustix::fs::{AtFlags, FileType, Mode, OFlags, open, openat, renameat, statat, unlinkat};
use talaria_app::config::{self, HermesConfig, LoadedConfig};

struct Snapshot {
    home: Option<PathBuf>,
    settings: LoadedConfig,
    bytes: Option<Vec<u8>>,
}

static STARTUP: OnceLock<Snapshot> = OnceLock::new();

/// The first installation wins, including when there is no settings file.
pub fn load_and_install(home: Option<&Path>) {
    STARTUP.get_or_init(|| {
        let (settings, bytes) = config::load_user_config_with_bytes(home);
        Snapshot {
            home: home.map(Path::to_owned),
            settings,
            bytes,
        }
    });
}

pub fn installed() -> Option<&'static LoadedConfig> {
    STARTUP.get().map(|snapshot| &snapshot.settings)
}

pub fn get_or_load(home: Option<&Path>) -> LoadedConfig {
    installed()
        .cloned()
        .unwrap_or_else(|| config::load_user_config_with_bytes(home).0)
}

pub fn hermes(home: Option<&Path>) -> HermesConfig {
    get_or_load(home).config.hermes
}

/// Inspect the backup independently. Its current state never changes the snapshot.
pub(crate) fn backup_status(home: Option<&Path>) -> (bool, bool, Option<u64>) {
    let Some(home) = home.filter(|path| !path.as_os_str().is_empty()) else {
        return (false, false, None);
    };
    let path = config::user_config_path(home).with_added_extension("last-good");
    let Ok(metadata) = path.symlink_metadata() else {
        return (false, false, None);
    };
    let age = metadata
        .modified()
        .ok()
        .map(|time| time.elapsed().unwrap_or_default().as_secs());
    let usable = metadata.is_file() && age.is_some() && {
        let state = config::load_file(&path).state;
        state.source == config::SettingsSource::File && state.problem.is_none()
    };
    (true, usable, age)
}

/// Save only the validated bytes from this home's original read.
pub fn remember_last_good(home: &Path) -> io::Result<bool> {
    let Some(snapshot) = STARTUP.get().filter(|s| s.home.as_deref() == Some(home)) else {
        return Ok(false);
    };
    let Some(bytes) = &snapshot.bytes else {
        return Ok(false);
    };
    write_backup(home, bytes)?;
    Ok(true)
}

pub(crate) fn remember_interactive() {
    if io::stdin().is_terminal()
        && io::stdout().is_terminal()
        && let Some(home) = STARTUP.get().and_then(|s| s.home.as_deref())
        && remember_last_good(home).is_err()
    {
        eprintln!("Talaria could not update ~/.talaria/config.toml.last-good.");
    }
}

fn write_backup(home: &Path, bytes: &[u8]) -> io::Result<()> {
    let folder = home.join(".talaria");
    let dir = open(
        &folder,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    let backup = "config.toml.last-good";
    match statat(&dir, backup, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(stat) if FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile => {}
        Err(rustix::io::Errno::NOENT) => {}
        Ok(_) => return Err(io::Error::other("backup is not a regular file")),
        Err(error) => return Err(error.into()),
    }

    // Keep creation, replacement and cleanup relative to the same open directory.
    // A concurrent rename of .talaria cannot redirect one of these operations.
    let temp = tempfile::Builder::new()
        .disable_cleanup(true)
        .make_in(&folder, |path| {
            let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
            let flags =
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            Ok(File::from(openat(
                &dir,
                name,
                flags,
                Mode::from_raw_mode(0o600),
            )?))
        })?;
    let name = temp.path().file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let result = (|| -> io::Result<()> {
        let mut file = temp.as_file();
        rustix::fs::fchmod(file, Mode::from_raw_mode(0o600))?;
        file.write_all(bytes)?;
        // Publish complete bytes atomically without making the first frame wait for disk flush.
        renameat(&dir, name, &dir, backup)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = unlinkat(&dir, name, AtFlags::empty());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_startup_and_setup_read_the_settings_file() {
        fn scan(dir: &Path, readers: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    scan(&path, readers);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let source = fs::read_to_string(&path).unwrap();
                    if source.contains("load_user_config") || source.contains("config::load_file") {
                        readers.push(path);
                    }
                }
            }
        }
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut readers = Vec::new();
        scan(&src, &mut readers);
        readers.sort();
        assert_eq!(
            readers,
            [src.join("setup_cmd.rs"), src.join("startup_config.rs")]
        );
    }

    #[test]
    fn backup_does_not_follow_a_linked_settings_folder() {
        let home = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(other.path(), home.path().join(".talaria")).unwrap();
        assert!(write_backup(home.path(), b"secret").is_err());
        assert_eq!(fs::read_dir(other.path()).unwrap().count(), 0);
    }
}
