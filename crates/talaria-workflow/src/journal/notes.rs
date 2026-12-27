//! The notes that the person left and the runner has not taken yet: a file for each in `notes`, in
//! the folder of the run. It is removed once the journal has the note.

use super::{
    JournalError, RunJournal, io_error,
    run_dir::{private_dir, private_file, random_hex, sync_dir},
};
use crate::swarm::notes::{LONGEST, Note, Reader};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

const FOLDER: &str = "notes";
/// The most bytes that such a file can need: every letter escaped, and the rest of it.
const MOST_BYTES: u64 = LONGEST as u64 * 12 + 1_000;

#[derive(Debug, Serialize, Deserialize)]
struct NoteFile {
    v: u32,
    swarm: u32,
    #[serde(flatten)]
    note: Note,
}

/// Leave a note for swarm `swarm` of the run in this folder.
pub(crate) fn leave(run: &Path, swarm: u32, to: Reader, text: &str) -> Result<Note, String> {
    let id = random_hex().map_err(|error| error.to_string())?;
    let note = Note::new(id, to, text)?;
    let write = || {
        let folder = run.join(FOLDER);
        match private_dir(&folder) {
            Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error),
            _ => {}
        }
        if !folder.symlink_metadata()?.is_dir() {
            return Err(std::io::Error::other("`notes` is no folder"));
        }
        let file = NoteFile {
            v: 1,
            swarm,
            note: note.clone(),
        };
        let tmp = folder.join(format!(".tmp-{}", note.id));
        let mut out = private_file(&tmp, true)?;
        out.write_all(&serde_json::to_vec(&file)?)?;
        out.sync_all()?;
        let linked = fs::hard_link(&tmp, place(&folder, &note.id));
        fs::remove_file(tmp)?;
        linked?;
        sync_dir(&folder)
    };
    write().map_err(|error| format!("the note could not be written: {error}"))?;
    Ok(note)
}

/// Take back a note that no runner has taken. False when it is gone already.
pub(crate) fn take_back(run: &Path, id: &str) -> bool {
    fs::remove_file(place(&run.join(FOLDER), id)).is_ok()
}

fn place(folder: &Path, id: &str) -> PathBuf {
    folder.join(format!("{id}.json"))
}

/// The files that are there, by their name. None for a run that nobody left a note for.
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

fn read(path: &Path) -> Result<NoteFile, String> {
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
    let read: NoteFile = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    let named = path.file_stem().and_then(|name| name.to_str());
    if read.v != 1 || named != Some(&read.note.id) {
        return Err("its name or its version is wrong".into());
    }
    // Whoever wrote it, its text is as clean as one from here.
    let note = Note::new(read.note.id, read.note.to, &read.note.text)?;
    Ok(NoteFile { note, ..read })
}

impl RunJournal {
    fn has_note(&self, id: &str) -> Result<bool, JournalError> {
        Ok(self.index.lock().map_err(io_error)?.swarms.has_note(id))
    }

    /// Wait for the next note for this swarm. The file of one that is on record is removed.
    pub(crate) async fn next_note(self: &Arc<Self>, swarm: u32) -> Note {
        let mut ticks = tokio::time::interval(Duration::from_secs(1));
        loop {
            ticks.tick().await;
            // An error is not worth a run, and the next look may find the note.
            if let Ok(Some(note)) = self.look_for_notes(swarm) {
                return note;
            }
        }
    }

    fn look_for_notes(&self, swarm: u32) -> Result<Option<Note>, JournalError> {
        for path in files(self.dir.path())? {
            let Ok(read) = read(&path) else {
                // Whoever left it is told that nobody took it.
                fs::rename(&path, path.with_extension("rejected"))?;
                continue;
            };
            if self.has_note(&read.note.id)? {
                fs::remove_file(&path)?;
                continue;
            }
            let mut handed = self.handed_notes.lock().map_err(io_error)?;
            if read.swarm == swarm && handed.insert(read.note.id.clone()) {
                return Ok(Some(read.note));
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
        let one = found.iter().find(|path| read(path).unwrap().note == first);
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
