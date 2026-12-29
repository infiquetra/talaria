//! Whether a theme file is another version than the one that was seen last.
//!
//! Nothing here runs on a timer. A look is asked for by a key press and compares the file's
//! metadata first, so an unchanged file costs no read.

use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::ThemeFile;
use super::load::{LoadError, open_file, parse_file};

/// How long a file that cannot be used is given before the second look. A program that saves can
/// leave it empty, half written or renamed away for a moment.
const SETTLE: Duration = Duration::from_millis(100);
/// How often such a file is looked at before the next key press gets to try.
const LOOKS: usize = 10;
/// Some file systems keep times in seconds, so a file written this recently can change again
/// without a new time.
const COARSE_TIME: Duration = Duration::from_secs(2);

/// What tells two versions of a file apart without reading them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    modified: Option<SystemTime>,
    size: u64,
    inode: u64,
    changed: (i64, i64),
}

impl Stamp {
    fn new(meta: &Metadata) -> Self {
        Self {
            modified: meta.modified().ok(),
            size: meta.len(),
            inode: meta.ino(),
            changed: (meta.ctime(), meta.ctime_nsec()),
        }
    }

    fn is_settled(&self) -> bool {
        self.modified
            .and_then(|time| time.elapsed().ok())
            .is_some_and(|age| age > COARSE_TIME)
    }
}

/// One version of a theme file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Version {
    Absent,
    /// The file cannot be opened, for this reason.
    Closed(String),
    Open {
        stamp: Stamp,
        /// `None` when the file is not read, such as one that is too large.
        text: Option<Arc<[u8]>>,
        /// False when the stamp alone cannot rule out a later change.
        is_settled: bool,
    },
}

impl Version {
    fn has_content_of(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Open { stamp, text, .. },
                Self::Open {
                    stamp: other_stamp,
                    text: other_text,
                    ..
                },
            ) => match (text, other_text) {
                (Some(text), Some(other)) => text == other,
                (None, None) => stamp == other_stamp,
                _ => false,
            },
            _ => self == other,
        }
    }
}

/// Theme `id` read once, with the version it was read from.
pub(super) fn read(config: &Path, id: &str) -> (Version, Result<ThemeFile, LoadError>) {
    match open_file(config, id) {
        Ok(open) => read_open(open),
        Err(error) => unopened(error),
    }
}

fn read_open(open: super::load::OpenFile) -> (Version, Result<ThemeFile, LoadError>) {
    // The stamp is older than the text, so a change in between is found by the next look.
    let stamp = Stamp::new(&open.meta);
    let is_settled = stamp.is_settled();
    let (label, bytes) = open.read();
    let version = Version::Open {
        stamp,
        text: bytes.as_ref().ok().map(|bytes| Arc::from(bytes.as_slice())),
        is_settled,
    };
    (version, bytes.and_then(|bytes| parse_file(&label, &bytes)))
}

fn unopened(error: LoadError) -> (Version, Result<ThemeFile, LoadError>) {
    let version = if error.absent {
        Version::Absent
    } else {
        Version::Closed(error.message.clone())
    };
    (version, Err(error))
}

/// A version that was not seen before.
#[derive(Debug)]
pub(crate) struct Found {
    pub version: Version,
    /// `None` when the text is the one seen last.
    pub file: Option<Result<ThemeFile, String>>,
}

/// Look at theme `id`. `None` when it is still the version `last`, or is being written.
pub(crate) fn look(config: &Path, id: &str, last: &Version) -> Option<Found> {
    look_with(config, id, last, || std::thread::sleep(SETTLE))
}

fn look_with(config: &Path, id: &str, last: &Version, mut settle: impl FnMut()) -> Option<Found> {
    let mut unusable = None;
    for _ in 0..LOOKS {
        let (version, file) = match open_file(config, id) {
            Ok(open) => {
                if let Version::Open {
                    stamp,
                    is_settled: true,
                    ..
                } = last
                    && *stamp == Stamp::new(&open.meta)
                {
                    return None;
                }
                read_open(open)
            }
            Err(error) => unopened(error),
        };
        if version.has_content_of(last) {
            return (version != *last).then_some(Found {
                version,
                file: None,
            });
        }
        let is_known = unusable
            .as_ref()
            .is_some_and(|earlier| version.has_content_of(earlier));
        if file.is_ok() || is_known {
            return Some(Found {
                version,
                file: Some(file.map_err(|error| error.message)),
            });
        }
        unusable = Some(version);
        settle();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const RED: &str = "schema = 1\n[palette]\naccent = '#ff0000'\n";
    const BLUE: &str = "schema = 1\n[palette]\naccent = '#0000ff'\n";

    fn folder() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("themes")).unwrap();
        let config = dir.path().join("config.toml");
        let file = dir.path().join("themes/mine.toml");
        fs::write(&file, RED).unwrap();
        (dir, config, file)
    }

    /// Give a file a time, so that no test depends on how fine the times of a disk are.
    fn age(file: &Path, seconds: u64) {
        let time = SystemTime::now() - Duration::from_secs(seconds);
        let file = fs::File::options().write(true).open(file).unwrap();
        file.set_modified(time).unwrap();
    }

    #[test]
    fn an_unchanged_file_and_a_touched_one_are_no_news() {
        let (_dir, config, file) = folder();
        age(&file, 60);
        let (version, theme) = read(&config, "mine");
        assert!(theme.is_ok());
        assert!(look(&config, "mine", &version).is_none());
        age(&file, 30);
        let found = look(&config, "mine", &version).expect("a new time");
        assert!(found.file.is_none(), "the text is the same");
        assert!(look(&config, "mine", &found.version).is_none());
    }

    #[test]
    fn another_text_of_the_same_size_counts_whatever_its_time() {
        let (dir, config, file) = folder();
        age(&file, 60);
        let (version, _) = read(&config, "mine");
        // An older copy that is moved into place.
        let copy = dir.path().join("copy.toml");
        fs::write(&copy, BLUE).unwrap();
        age(&copy, 600);
        fs::rename(&copy, &file).unwrap();
        let found = look(&config, "mine", &version).expect("another file");
        assert_eq!(found.file, Some(super::super::load(&config, "mine")));

        // Written in place a moment after it was read, on a disk that may keep whole seconds.
        fs::write(&file, RED).unwrap();
        let (version, _) = read(&config, "mine");
        fs::write(&file, BLUE).unwrap();
        let found = look(&config, "mine", &version).expect("another text");
        assert!(matches!(found.file, Some(Ok(_))));
    }

    #[test]
    fn a_file_that_cannot_be_used_is_news_once() {
        let (_dir, config, file) = folder();
        let (mut version, _) = read(&config, "mine");
        let spoil: [fn(&Path); 4] = [
            |file| fs::write(file, "schema = 999\n").unwrap(),
            |file| fs::write(file, [0xff, 0xfe]).unwrap(),
            |file| fs::remove_file(file).unwrap(),
            |file| fs::create_dir(file).unwrap(),
        ];
        for (name, spoil) in ["schema", "text", "gone", "folder"].iter().zip(spoil) {
            spoil(&file);
            let found = look(&config, "mine", &version).unwrap_or_else(|| panic!("{name}"));
            let error = found.file.expect("not read before").unwrap_err();
            assert!(error.starts_with("themes/mine.toml: "), "{name}: {error}");
            version = found.version;
            let again = look(&config, "mine", &version);
            assert!(again.is_none_or(|found| found.file.is_none()), "{name}");
        }
        fs::remove_dir(&file).unwrap();
        fs::write(&file, RED).unwrap();
        let found = look(&config, "mine", &version).expect("it is back");
        assert!(matches!(found.file, Some(Ok(_))));
    }

    #[test]
    fn a_file_that_is_half_written_or_moved_away_for_a_moment_is_not_broken() {
        let (_dir, config, file) = folder();
        let (version, _) = read(&config, "mine");
        for spoil in [
            |file: &Path| fs::write(file, "schema =").unwrap(),
            |file: &Path| fs::remove_file(file).unwrap(),
        ] {
            spoil(&file);
            let found = look_with(&config, "mine", &version, || {
                fs::write(&file, BLUE).unwrap()
            });
            let found = found.expect("a new version");
            assert!(matches!(found.file, Some(Ok(_))), "{:?}", found.file);
        }
        // A program that never stops writing is left alone until the next look.
        fs::write(&file, "schema =").unwrap();
        let mut count = 0;
        let found = look_with(&config, "mine", &version, || {
            count += 1;
            fs::write(&file, format!("schema = {count}{count}\n")).unwrap();
        });
        assert!(found.is_none() && count == LOOKS, "{count} {found:?}");
    }
}
