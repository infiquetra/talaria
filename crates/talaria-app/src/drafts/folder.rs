//! The folder that keeps drafts. A saved revision is a file of its own that is never written
//! again, so what was approved stays what it was.

use super::MAX_BYTES;
use rustix::fs::{Mode, OFlags, open, openat};
use std::{
    fs::File,
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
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
#[derive(Clone)]
pub(crate) struct Snapshot {
    pub(crate) path: PathBuf,
    pub(crate) revision: String,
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
}
