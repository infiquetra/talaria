//! The folder that keeps drafts. A saved revision is a file of its own that is never written
//! again, so what was approved stays what it was.

use super::MAX_BYTES;
use rustix::fs::{Mode, OFlags, open, openat};
use std::{
    cmp::Reverse,
    fs::File,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    time::SystemTime,
};
use talaria_workflow::hivecode_plan::revision;

/// One kind of draft, and what the messages about it say.
pub(crate) struct Kind {
    /// The end of its file names, such as `.plan.json`.
    pub(crate) ending: &'static str,
    /// Whose drafts they are, and what one is called.
    pub(crate) of: &'static str,
    pub(crate) noun: &'static str,
    /// The files it can be read from.
    pub(crate) formats: &'static str,
}

impl Kind {
    /// A path in `folder` that no draft has yet.
    pub(crate) fn new_path(&self, folder: &Path) -> PathBuf {
        let id = crate::commands::fresh_submission_id();
        folder.join(format!("{id}{}", self.ending))
    }
}

/// A draft file, and the revision its bytes had.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub path: PathBuf,
    pub revision: String,
}

/// The drafts folder, held open so that no read lands in another one put in its place.
pub(crate) struct Folder {
    path: PathBuf,
    dir: File,
    kind: &'static Kind,
}

impl Folder {
    pub(crate) fn open(path: &Path, kind: &'static Kind) -> io::Result<Self> {
        Ok(Self {
            path: path.to_owned(),
            dir: open_dir(path)?,
            kind,
        })
    }

    pub(crate) fn new_path(&self) -> PathBuf {
        self.kind.new_path(&self.path)
    }

    /// Read the draft of this name.
    pub(crate) fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.read_in(&self.dir, path)
    }

    /// Read a file that a person named, inside the workspace or this folder.
    ///
    /// Walk the untrusted suffix using held directory descriptors. A rename or a symlink
    /// at any level cannot redirect the next open outside the selected root.
    pub(crate) fn read_import(&self, workspace: &Path, source: &Path) -> Result<Vec<u8>, String> {
        let Kind {
            of, noun, formats, ..
        } = self.kind;
        let absolute = workspace.join(source);
        let (root, relative) = if let Ok(relative) = absolute.strip_prefix(&self.path) {
            (self.dir.try_clone(), relative)
        } else if workspace.is_absolute()
            && let Ok(relative) = absolute.strip_prefix(workspace)
        {
            (open_dir(workspace), relative)
        } else {
            return Err(format!(
                "Choose a {noun} inside the workspace or the {of} drafts folder."
            ));
        };
        let mut directory =
            root.map_err(|error| format!("Cannot open the {noun} folder: {error}"))?;
        let mut components = relative.components();
        let Some(Component::Normal(name)) = components.next_back() else {
            return Err(format!("Choose a regular {formats} {noun} file."));
        };
        for component in components {
            let Component::Normal(name) = component else {
                return Err(format!(
                    "The {noun} path must stay inside its workspace or drafts folder."
                ));
            };
            directory = File::from(
                openat(&directory, name, DIRECTORY_FLAGS, Mode::empty())
                    .map_err(|error| format!("Cannot open a folder in the {noun} path: {error}"))?,
            );
        }
        self.read_in(&directory, Path::new(name))
            .map_err(|error| format!("Cannot read the {of} {noun}: {error}"))
    }

    /// Keep `bytes` as a revision of the draft at `source`, in a file of its own.
    pub(crate) fn keep(&self, source: &Path, bytes: &[u8]) -> Result<Snapshot, String> {
        let Kind {
            ending, of, noun, ..
        } = self.kind;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(format!("The {noun} exceeds 1 MiB."));
        }
        let revision = revision(bytes);
        let name = source
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(|name| name.strip_suffix(ending))
            .ok_or_else(|| format!("Invalid {of} draft file name."))?;
        let path = source.with_file_name(format!("{name}.{revision}{ending}"));
        let write = || -> io::Result<()> {
            let parent = source
                .parent()
                .ok_or_else(|| io::Error::other("missing draft folder"))?;
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            file.write_all(bytes)?;
            file.as_file().sync_all()?;
            match file.persist_noclobber(&path) {
                Ok(_) => Ok(()),
                Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
                Err(error) => Err(error.error),
            }
        };
        write().map_err(|error| format!("Cannot save the {of} {noun}: {error}"))?;
        if self
            .read(&path)
            .map_err(|error| format!("Cannot verify the saved {noun}: {error}"))?
            != bytes
        {
            return Err(
                "The revision file already contains different bytes. Ask for a new draft in chat."
                    .into(),
            );
        }
        Ok(Snapshot { path, revision })
    }

    /// Put `bytes` in the file that `last` was read from or written to. When something else has
    /// changed that file since, or there is none yet, they go to a new file named after `stem`.
    pub(crate) fn save(
        &self,
        last: Option<&Snapshot>,
        stem: &str,
        bytes: &[u8],
    ) -> Result<Snapshot, String> {
        let Kind {
            ending, of, noun, ..
        } = self.kind;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(format!("The {noun} exceeds 1 MiB."));
        }
        let write = || -> io::Result<PathBuf> {
            let mut file = tempfile::NamedTempFile::new_in(&self.path)?;
            file.write_all(bytes)?;
            file.as_file().sync_all()?;
            let is_same = |last: &&Snapshot| {
                let now = self.read(&last.path);
                now.is_ok_and(|now| revision(&now) == last.revision)
            };
            if let Some(last) = last.filter(is_same) {
                file.persist(&last.path)?;
                return Ok(last.path.clone());
            }
            let mut number = 1;
            loop {
                let path = self.path.join(match number {
                    1 => format!("{stem}{ending}"),
                    _ => format!("{stem}-{number}{ending}"),
                });
                match file.persist_noclobber(&path) {
                    Ok(_) => return Ok(path),
                    Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                        file = error.file;
                        number += 1;
                    }
                    Err(error) => return Err(error.error),
                }
            }
        };
        // One Talaria at a time, so that no other writes between the look and the change.
        let path = self.dir.lock().and_then(|()| {
            let path = write();
            self.dir.unlock()?;
            path
        });
        Ok(Snapshot {
            path: path.map_err(|error| format!("Cannot save the {of} {noun}: {error}"))?,
            revision: revision(bytes),
        })
    }

    /// The drafts in the folder, the one that was changed last first, at most `most` of them.
    pub(crate) fn list(&self, most: usize) -> io::Result<Vec<(PathBuf, SystemTime)>> {
        let mut drafts = Vec::new();
        for entry in std::fs::read_dir(&self.path)? {
            let entry = entry?;
            let name = entry.file_name();
            if name.to_str().is_some_and(|n| n.ends_with(self.kind.ending)) {
                drafts.push((self.path.join(name), entry.metadata()?.modified()?));
            }
        }
        drafts.sort_by_key(|(_, changed)| Reverse(*changed));
        drafts.truncate(most);
        Ok(drafts)
    }

    fn read_in(&self, dir: &File, path: &Path) -> io::Result<Vec<u8>> {
        let noun = self.kind.noun;
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::other("missing draft file name"))?;
        let file = File::from(openat(
            dir,
            name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Err(io::Error::other(format!(
                "expected a regular {noun} file of at most 1 MiB"
            )));
        }
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(io::Error::other(format!("the {noun} exceeds 1 MiB")));
        }
        Ok(bytes)
    }
}

const DIRECTORY_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

fn open_dir(path: &Path) -> io::Result<File> {
    Ok(open(path, DIRECTORY_FLAGS, Mode::empty()).map(File::from)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    static RECIPE: Kind = Kind {
        ending: ".recipe.json",
        of: "kitchen",
        noun: "recipe",
        formats: "JSON",
    };

    #[test]
    fn a_kind_names_its_files_and_speaks_of_them_in_its_own_words() {
        let root = tempfile::tempdir().unwrap();
        let folder = Folder::open(root.path(), &RECIPE).unwrap();
        let draft = folder.new_path();
        assert_eq!(draft.parent(), Some(root.path()));

        let kept = folder.keep(&draft, b"{}").unwrap();
        assert_eq!(kept.revision, revision(b"{}"));
        let name = draft.to_str().unwrap().strip_suffix(".recipe.json");
        let expected = format!("{}.{}.recipe.json", name.unwrap(), kept.revision);
        assert_eq!(kept.path, Path::new(&expected));
        assert_eq!(folder.read(&kept.path).unwrap(), b"{}");

        let refused = |result: Result<Vec<u8>, String>| result.err().unwrap();
        let workspace = root.path().join("workspace");
        assert_eq!(
            refused(folder.read_import(&workspace, Path::new("/elsewhere/soup.json"))),
            "Choose a recipe inside the workspace or the kitchen drafts folder."
        );
        assert_eq!(
            refused(folder.read_import(root.path(), Path::new("."))),
            "Choose a regular JSON recipe file."
        );
        assert_eq!(
            refused(folder.read_import(root.path(), Path::new("a/../soup.json"))),
            "Cannot open a folder in the recipe path: No such file or directory (os error 2)"
        );
        let plan = root.path().join("soup.plan.json");
        assert_eq!(
            folder.keep(&plan, b"{}").err().unwrap(),
            "Invalid kitchen draft file name."
        );
        let large = vec![b' '; MAX_BYTES as usize + 1];
        assert_eq!(
            folder.keep(&draft, &large).err().unwrap(),
            "The recipe exceeds 1 MiB."
        );
    }

    #[test]
    fn a_kept_revision_is_never_written_again() {
        let root = tempfile::tempdir().unwrap();
        let folder = Folder::open(root.path(), &RECIPE).unwrap();
        let draft = folder.new_path();
        let kept = folder.keep(&draft, b"{}").unwrap();
        assert_eq!(folder.keep(&draft, b"{}").unwrap().path, kept.path);

        std::fs::write(&kept.path, b"[]").unwrap();
        assert!(folder.keep(&draft, b"{}").is_err());
        assert_eq!(folder.read(&kept.path).unwrap(), b"[]");
    }
    #[test]
    fn a_file_that_something_else_changed_is_left_alone() {
        let root = tempfile::tempdir().unwrap();
        let folder = Folder::open(root.path(), &RECIPE).unwrap();
        let first = folder.save(None, "soup", b"1").unwrap();
        assert_eq!(first.path, root.path().join("soup.recipe.json"));
        assert_eq!(first.revision, revision(b"1"));
        let second = folder.save(Some(&first), "soup", b"2").unwrap();
        assert_eq!(second.path, first.path);
        assert_eq!(folder.read(&second.path).unwrap(), b"2");
        let mode = std::fs::metadata(&second.path).unwrap().permissions();
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
            0o600
        );

        std::fs::write(&first.path, b"theirs").unwrap();
        let ours = folder.save(Some(&second), "soup", b"3").unwrap();
        assert_eq!(ours.path, root.path().join("soup-2.recipe.json"));
        assert_eq!(folder.read(&first.path).unwrap(), b"theirs");
        assert_eq!(folder.read(&ours.path).unwrap(), b"3");
        // Another draft of the same name gets a file of its own.
        let other = folder.save(None, "soup", b"4").unwrap();
        assert_eq!(other.path, root.path().join("soup-3.recipe.json"));
        // A file that is gone is made again.
        std::fs::remove_file(&other.path).unwrap();
        let again = folder.save(Some(&other), "soup-3", b"5").unwrap();
        assert_eq!(again.path, other.path);

        let large = vec![b' '; MAX_BYTES as usize + 1];
        let refused = folder.save(Some(&again), "soup", &large);
        assert_eq!(refused.err().unwrap(), "The recipe exceeds 1 MiB.");
        assert_eq!(folder.read(&again.path).unwrap(), b"5");
        // Nothing half-written stays behind.
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 3);
    }

    /// Two windows with the same draft: one file has the one change, and one the other.
    #[test]
    fn of_two_changes_at_the_same_time_none_is_lost() {
        let root = tempfile::tempdir().unwrap();
        let start = Folder::open(root.path(), &RECIPE).unwrap();
        let start = start.save(None, "soup", b"0").unwrap();
        std::thread::scope(|scope| {
            for window in 1..=8 {
                let (root, start) = (root.path(), &start);
                scope.spawn(move || {
                    let folder = Folder::open(root, &RECIPE).unwrap();
                    let bytes = window.to_string();
                    folder.save(Some(start), "soup", bytes.as_bytes()).unwrap();
                });
            }
        });
        let folder = Folder::open(root.path(), &RECIPE).unwrap();
        let files = folder.list(100).unwrap();
        let mut found: Vec<_> = files
            .iter()
            .map(|(path, _)| folder.read(path).unwrap()[0])
            .collect();
        found.sort_unstable();
        assert_eq!(found, b"12345678");
    }

    #[test]
    fn the_draft_that_was_changed_last_is_the_first() {
        let root = tempfile::tempdir().unwrap();
        let folder = Folder::open(root.path(), &RECIPE).unwrap();
        for (name, age) in [("a", 30), ("b", 10), ("c", 20)] {
            let draft = folder.save(None, name, b"{}").unwrap();
            let file = File::options().write(true).open(draft.path).unwrap();
            let changed = SystemTime::now() - std::time::Duration::from_secs(age);
            file.set_modified(changed).unwrap();
        }
        std::fs::write(root.path().join("d.plan.json"), b"{}").unwrap();
        let names = |most| -> Vec<String> {
            let drafts = folder.list(most).unwrap();
            let name = |(path, _): &(PathBuf, _)| {
                path.file_name().unwrap().to_str().unwrap()[..1].to_owned()
            };
            drafts.iter().map(name).collect()
        };
        assert_eq!(names(9), ["b", "c", "a"]);
        assert_eq!(names(2), ["b", "c"]);
    }
}
