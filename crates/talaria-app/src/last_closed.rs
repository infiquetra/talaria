//! When Talaria was last closed, for each gateway and profile, in a small file that all windows
//! on this computer share. The times are from the clock of Hermes.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use talaria_core::meanwhile::Kept;

/// The file's name in Talaria's own folder.
pub(crate) const FILE: &str = "last-closed.json";
/// A larger file is not one of Talaria's.
const LIMIT: u64 = 1024 * 1024;
/// How many gateways are kept. The one that was used least lately goes first.
const GATEWAYS: usize = 40;

/// What is kept about the profiles of one gateway.
pub(crate) type Profiles = BTreeMap<String, Kept>;

#[derive(Debug, Default, Serialize, Deserialize)]
struct Contents {
    gateways: BTreeMap<String, Profiles>,
}

/// The file, for one gateway.
#[derive(Clone, Debug)]
pub(crate) struct LastClosed {
    path: PathBuf,
    gateway: String,
}

impl LastClosed {
    pub(crate) fn new(path: PathBuf, gateway: String) -> Self {
        Self { path, gateway }
    }

    /// Change what is kept about this gateway while no other window can. A missing or broken
    /// file has nothing in it. An error means that the file is as it was.
    pub(crate) fn change<T>(&self, change: impl FnOnce(&mut Profiles) -> T) -> io::Result<T> {
        let parent = self.path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent)?;
        // The file is replaced and not written to, so its own permission has to be asked.
        if std::fs::metadata(&self.path).is_ok_and(|found| found.permissions().readonly()) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let lock = open(&self.beside("lock"))?;
        lock.lock()?;
        let mut contents = read(&self.path).unwrap_or_default();
        let known = contents.gateways.entry(self.gateway.clone()).or_default();
        let changed = change(known);
        contents.forget_old(&self.gateway);
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer(&mut file, &contents)?;
        file.flush()?;
        file.persist(&self.path).map_err(|error| error.error)?;
        Ok(changed)
    }

    /// Say that a window is open on this gateway. The answer lasts until it is dropped or the
    /// program ends, however it ends.
    pub(crate) fn enter(&self) -> Window {
        // Without the file nothing can tell the windows apart, so each one counts as the only one.
        let hash = hermes_client::home_hash(&self.gateway);
        let Ok(file) = open(&self.beside(&format!("{hash}.open"))) else {
            return Window {
                is_alone: true,
                _file: None,
            };
        };
        let is_alone = !matches!(file.try_lock(), Err(TryLockError::WouldBlock));
        // Only for a moment does another window hold it for itself.
        let _ = file.lock_shared();
        Window {
            is_alone,
            _file: Some(file),
        }
    }

    fn beside(&self, end: &str) -> PathBuf {
        let mut path = self.path.clone().into_os_string();
        path.push(".");
        path.push(end);
        path.into()
    }
}

impl Contents {
    fn forget_old(&mut self, except: &str) {
        while self.gateways.len() > GATEWAYS {
            let last = |profiles: &Profiles| {
                let times = profiles.values().map(|kept| kept.at);
                times.fold(0.0, f64::max)
            };
            let oldest = self
                .gateways
                .iter()
                .filter(|(gateway, _)| *gateway != except)
                .min_by(|left, right| last(left.1).total_cmp(&last(right.1)))
                .map(|(gateway, _)| gateway.clone());
            match oldest {
                Some(gateway) => self.gateways.remove(&gateway),
                None => return,
            };
        }
    }
}

/// A window that is open on a gateway.
#[derive(Debug)]
pub(crate) struct Window {
    /// Whether no other window was open when this one came.
    pub(crate) is_alone: bool,
    _file: Option<File>,
}

fn open(path: &Path) -> io::Result<File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
}

fn read(path: &Path) -> Option<Contents> {
    let mut text = String::new();
    let file = File::open(path).ok()?;
    file.take(LIMIT + 1).read_to_string(&mut text).ok()?;
    if text.len() as u64 > LIMIT {
        return None;
    }
    serde_json::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn at(folder: &Path, gateway: &str) -> LastClosed {
        LastClosed::new(folder.join(FILE), gateway.into())
    }

    fn known(file: &LastClosed) -> Profiles {
        file.change(|profiles| profiles.clone()).expect("the file")
    }

    fn put(file: &LastClosed, profile: &str, time: f64) {
        file.change(|profiles| profiles.insert(profile.into(), Kept::at(time)))
            .expect("the file");
    }

    #[test]
    fn each_gateway_and_profile_has_its_own_time() {
        let folder = tempfile::tempdir().expect("a folder");
        let (here, there) = (at(folder.path(), "here"), at(folder.path(), "there"));
        assert!(known(&here).is_empty());
        put(&here, "default", 5.0);
        put(&here, "work", 6.5);
        put(&there, "default", 7.0);
        assert_eq!(known(&here)["default"], Kept::at(5.0));
        assert_eq!(known(&here)["work"], Kept::at(6.5));
        assert_eq!(known(&there).len(), 1);
        let mode = std::fs::metadata(folder.path().join(FILE)).expect("the file");
        assert_eq!(mode.permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_broken_file_is_empty_and_is_replaced() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = at(folder.path(), "here");
        for text in [
            "",
            "{\"gateways\": 5}",
            "\u{0}\u{1}",
            "{\"gateways\":{\"here\":{\"default\":{}}}}",
        ] {
            std::fs::write(folder.path().join(FILE), text).expect("the file");
            assert!(known(&file).is_empty(), "{text:?}");
            put(&file, "default", 5.0);
            assert_eq!(known(&file)["default"].at, 5.0);
        }
    }

    #[test]
    fn a_file_that_cannot_be_written_is_an_error_and_stays() {
        let folder = tempfile::tempdir().expect("a folder");
        let file = at(folder.path(), "here");
        put(&file, "default", 5.0);
        let path = folder.path().join(FILE);
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o400)).expect("read-only");
        let before = std::fs::read(&path).expect("the file");
        assert!(file.change(|profiles| profiles.clear()).is_err());
        assert_eq!(std::fs::read(&path).expect("the file"), before);

        let blocked = LastClosed::new(path.join("below a file").join(FILE), "here".into());
        assert!(blocked.change(|_| ()).is_err());
        assert!(blocked.enter().is_alone);
    }

    #[test]
    fn a_window_knows_whether_another_one_is_open_on_its_gateway() {
        let folder = tempfile::tempdir().expect("a folder");
        let (here, there) = (at(folder.path(), "here"), at(folder.path(), "there"));
        let first = here.enter();
        assert!(first.is_alone);
        assert!(there.enter().is_alone);
        let second = here.enter();
        assert!(!second.is_alone);
        drop(first);
        assert!(!here.enter().is_alone, "the second one is still open");
        drop(second);
        assert!(here.enter().is_alone);
    }

    #[test]
    fn the_gateway_that_was_used_least_lately_is_forgotten() {
        let folder = tempfile::tempdir().expect("a folder");
        for number in 0..=GATEWAYS {
            let time = 100.0 + number as f64;
            put(&at(folder.path(), &format!("g{number}")), "default", time);
        }
        let contents = read(&folder.path().join(FILE)).expect("the file");
        assert_eq!(contents.gateways.len(), GATEWAYS);
        assert!(!contents.gateways.contains_key("g0"));
    }
}
