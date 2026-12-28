//! What the person wants of a running swarm and the runner has not taken yet: a file for each wish in
//! `wishes`, in the folder of the run. It is removed once the journal has it.

use super::{
    JournalError, RunJournal, io_error,
    run_dir::{private_dir, private_file, random_hex, sync_dir},
};
use crate::swarm::{
    added::Addition,
    limits::{Limits, Raise},
    notes::{LONGEST, Note, Reader},
    shift::Shift,
    wishes::{Stop, Wish},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const FOLDER: &str = "wishes";
/// The most bytes that such a file can need: every letter escaped, and the rest of it.
const MOST_BYTES: u64 = LONGEST as u64 * 12 + 1_000;

#[derive(Debug, Serialize, Deserialize)]
struct WishFile {
    v: u32,
    swarm: u32,
    #[serde(flatten)]
    wish: Wish,
}

/// Leave a note for swarm `swarm` of the run in this folder.
pub(crate) fn leave(run: &Path, swarm: u32, to: Reader, text: &str) -> Result<Note, String> {
    let note = Note::new(new_id()?, to, text)?;
    write(run, swarm, Wish::Note(note.clone()))?;
    Ok(note)
}

/// Want this piece of swarm `swarm` to end.
pub(crate) fn stop(run: &Path, swarm: u32, piece: &str) -> Result<Stop, String> {
    let stop = Stop {
        id: new_id()?,
        piece: piece.into(),
    };
    write(run, swarm, Wish::Stop(stop.clone()))?;
    Ok(stop)
}

/// Go on up to these limits, as they were approved.
pub(crate) fn raise(run: &Path, swarm: u32, to: Limits, revision: &str) -> Result<Raise, String> {
    let raise = Raise {
        id: new_id()?,
        to,
        revision: revision.into(),
    };
    write(run, swarm, Wish::Raise(raise.clone()))?;
    Ok(raise)
}

/// Start the next turn of this piece on this step, as it was approved.
pub(crate) fn shift(
    run: &Path,
    swarm: u32,
    piece: &str,
    step: usize,
    revision: &str,
) -> Result<Shift, String> {
    let shift = Shift {
        id: new_id()?,
        piece: piece.into(),
        step,
        revision: revision.into(),
    };
    write(run, swarm, Wish::Shift(shift.clone()))?;
    Ok(shift)
}

/// Let a role use one more model, as it was approved. The answer has its id.
pub(crate) fn add(
    run: &Path,
    swarm: u32,
    approved: &Addition,
    at_ms: i64,
) -> Result<Addition, String> {
    let addition = Addition {
        id: new_id()?,
        at_ms,
        ..approved.clone()
    };
    write(run, swarm, Wish::Addition(addition.clone()))?;
    Ok(addition)
}

/// Whether the execution that begins is made with this wish.
fn is_for_the_start(wish: &Wish) -> bool {
    matches!(wish, Wish::Raise(_) | Wish::Addition(_))
}

/// The raises and the models that nobody has taken yet, with the numbers of their swarms, in the
/// order in which they will be.
pub(super) fn waiting(run: &Path) -> Vec<(u32, Wish)> {
    let files = files(run).unwrap_or_default().into_iter();
    let read = files.filter_map(|path| read(&path).ok());
    let read = read.filter(|file| is_for_the_start(&file.wish));
    read.map(|file| (file.swarm, file.wish)).collect()
}

fn new_id() -> Result<String, String> {
    random_hex().map_err(|error| error.to_string())
}

fn write(run: &Path, swarm: u32, wish: Wish) -> Result<(), String> {
    let write = || {
        let folder = run.join(FOLDER);
        match private_dir(&folder) {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
            _ => {}
        }
        if !folder.symlink_metadata()?.is_dir() {
            return Err(std::io::Error::other("`wishes` is no folder"));
        }
        let id = wish.id().to_owned();
        let file = WishFile { v: 1, swarm, wish };
        let tmp = folder.join(format!(".tmp-{id}"));
        let mut out = private_file(&tmp, true)?;
        out.write_all(&serde_json::to_vec(&file)?)?;
        out.sync_all()?;
        let linked = fs::hard_link(&tmp, place(&folder, &id));
        fs::remove_file(tmp)?;
        linked?;
        sync_dir(&folder)
    };
    write().map_err(|error| format!("it could not be written: {error}"))
}

/// Take back a wish that no runner has taken. False when it is gone already.
pub(crate) fn take_back(run: &Path, id: &str) -> bool {
    fs::remove_file(place(&run.join(FOLDER), id)).is_ok()
}

fn place(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.json"))
}

/// The files that are there, by their name. None for a run of which nobody wants anything.
fn files(run: &Path) -> std::io::Result<Vec<PathBuf>> {
    let folder = run.join(FOLDER);
    match folder.symlink_metadata() {
        Ok(found) if found.is_dir() => {}
        Ok(_) => return Ok(Vec::new()),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    }
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().is_some_and(|end| end == "json") {
            files.push(path);
        }
    }
    // Those that were left first come first.
    files.sort_by_cached_key(|path| {
        let written = path.symlink_metadata().and_then(|found| found.modified());
        (written.ok(), path.clone())
    });
    Ok(files)
}

fn read(path: &Path) -> Result<WishFile, String> {
    let found = path.symlink_metadata().map_err(|error| error.to_string())?;
    if !found.is_file() || found.len() > MOST_BYTES {
        return Err("it is no ordinary file, or too long".into());
    }
    let file = crate::untrusted_file::open_read_only(path).map_err(|error| error.to_string())?;
    let opened = file.metadata().map_err(|error| error.to_string())?;
    if !opened.is_file() {
        return Err("it is no ordinary file".into());
    }
    let mut bytes = Vec::new();
    let mut part = file.take(MOST_BYTES + 1);
    part.read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    let read: WishFile = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    let named = path.file_stem().and_then(|name| name.to_str());
    if read.v != 1 || named != Some(read.wish.id()) {
        return Err("its name or its version is wrong".into());
    }
    let wish = match read.wish {
        // Whoever wrote it, its text is as clean as one from here.
        Wish::Note(note) => Wish::Note(Note::new(note.id, note.to, &note.text)?),
        wish => wish,
    };
    Ok(WishFile { wish, ..read })
}

impl RunJournal {
    fn has_wish(&self, id: &str) -> Result<bool, JournalError> {
        Ok(self.index.lock().map_err(io_error)?.swarms.has_wish(id))
    }

    /// Wait for the next wish for this swarm. The file of one that is on record is removed.
    /// A raise or a model stays there while `is_stopping`: then it counts from the next resume.
    pub(crate) async fn next_wish(
        self: &Arc<Self>,
        swarm: u32,
        is_stopping: impl Fn() -> bool,
    ) -> Wish {
        let mut ticks = tokio::time::interval(Duration::from_secs(1));
        loop {
            ticks.tick().await;
            // An error is not worth a run, and the next look may find it.
            let is_meant = |wish: &Wish| !is_for_the_start(wish) || !is_stopping();
            if let Ok(Some(wish)) = self.look_for_wishes(swarm, is_meant) {
                return wish;
            }
        }
    }

    /// The next raise or model that this execution was made with. One that came after that is taken
    /// like any other wish, and then the budget goes up, or the model gets work.
    pub(crate) fn waiting_wish(&self, swarm: u32) -> Option<Wish> {
        let seen = self.seen_wishes.get();
        let is_seen =
            |wish: &Wish| is_for_the_start(wish) && seen.is_some_and(|ids| ids.contains(wish.id()));
        self.look_for_wishes(swarm, is_seen).ok().flatten()
    }

    fn look_for_wishes(
        &self,
        swarm: u32,
        is_meant: impl Fn(&Wish) -> bool,
    ) -> Result<Option<Wish>, JournalError> {
        for path in files(self.dir.path())? {
            let Ok(read) = read(&path) else {
                // Whoever left it is told that nobody took it.
                fs::rename(&path, path.with_extension("rejected"))?;
                continue;
            };
            if self.has_wish(read.wish.id())? {
                fs::remove_file(&path)?;
                continue;
            }
            if !is_meant(&read.wish) {
                continue;
            }
            let mut handed = self.handed_wishes.lock().map_err(io_error)?;
            if read.swarm == swarm && handed.insert(read.wish.id().to_owned()) {
                return Ok(Some(read.wish));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left(run: &Path) -> Note {
        leave(run, 1, Reader::Everybody, "Look\nat it.").unwrap()
    }

    #[test]
    fn a_note_is_there_until_it_is_taken_back() {
        let run = tempfile::tempdir().unwrap();
        assert!(files(run.path()).unwrap().is_empty());
        let (first, second) = (left(run.path()), left(run.path()));
        assert_ne!(first.id, second.id);
        let found = files(run.path()).unwrap();
        assert_eq!(found.len(), 2);
        let one = found
            .iter()
            .find(|path| matches!(read(path).unwrap().wish, Wish::Note(note) if note == first));
        assert_eq!(read(one.unwrap()).unwrap().swarm, 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| path.metadata().unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(one.unwrap()), 0o600);
            assert_eq!(mode(&run.path().join(FOLDER)), 0o700);
        }
        assert!(take_back(run.path(), &first.id));
        assert!(!take_back(run.path(), &first.id));
        assert_eq!(files(run.path()).unwrap().len(), 1);
    }

    #[test]
    fn a_stop_and_a_note_are_told_apart() {
        let run = tempfile::tempdir().unwrap();
        let wanted = stop(run.path(), 2, "parser").unwrap();
        let found = files(run.path()).unwrap();
        let file = read(&found[0]).unwrap();
        assert_eq!((file.swarm, file.wish), (2, Wish::Stop(wanted)));
        let path = run.path().join(FOLDER).join("odd.json");
        let both = br#"{"v":1,"swarm":1,"id":"odd","piece":"parser","text":"Hello."}"#;
        fs::write(&path, both).unwrap();
        assert!(read(&path).is_err());
    }

    #[test]
    fn what_is_no_note_is_not_read() {
        let run = tempfile::tempdir().unwrap();
        let note = left(run.path());
        let folder = run.path().join(FOLDER);
        let whole = fs::read(place(&folder, &note.id)).unwrap();
        let odd = |name: &str, bytes: &[u8]| {
            let path = folder.join(name);
            fs::write(&path, bytes).unwrap();
            read(&path).unwrap_err()
        };
        assert!(odd("other.json", &whole).contains("name"));
        assert!(odd("long.json", &vec![b' '; MOST_BYTES as usize + 1]).contains("too long"));
        odd("half.json", &whole[..20]);
        let empty = br#"{"v":1,"swarm":1,"id":"empty","to":"all","text":" \u001b "}"#;
        assert!(odd("empty.json", empty).contains("empty"));
        #[cfg(unix)]
        {
            let link = folder.join("link.json");
            std::os::unix::fs::symlink(place(&folder, &note.id), &link).unwrap();
            assert!(read(&link).unwrap_err().contains("no ordinary file"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_leads_elsewhere_is_not_used() {
        let run = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(other.path(), run.path().join(FOLDER)).unwrap();
        assert!(leave(run.path(), 1, Reader::Everybody, "Hello.").is_err());
        assert!(files(run.path()).unwrap().is_empty());
        assert_eq!(fs::read_dir(other.path()).unwrap().count(), 0);
    }
}
