use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Component, Path, PathBuf},
};

/// Open attacker-controlled input without following a final symlink or waiting on a named pipe.
pub(crate) fn open_read_only(path: &Path) -> io::Result<File> {
    #[cfg(unix)]
    {
        let fd = rustix::fs::open(
            path,
            rustix::fs::OFlags::RDONLY
                | rustix::fs::OFlags::CLOEXEC
                | rustix::fs::OFlags::NOFOLLOW
                | rustix::fs::OFlags::NONBLOCK,
            rustix::fs::Mode::empty(),
        )?;
        Ok(File::from(fd))
    }
    #[cfg(not(unix))]
    {
        File::open(path)
    }
}

/// Open a file of Talaria's own with `options`. A link in its place is an error.
pub(crate) fn open_own(path: &Path, options: &mut OpenOptions) -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NOFOLLOW.bits().cast_signed());
    }
    options.open(path)
}

/// Something that stands where Talaria keeps a file or folder of its own.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "{} is {what}. Talaria opens and removes nothing there. Move it away, then give the same command again",
    path.display()
)]
pub(crate) struct InTheWay {
    pub path: PathBuf,
    pub what: String,
}

/// The first thing on the way to `path` that is not a real folder, or `path` itself when that is
/// a link.
pub(crate) fn on_the_way(path: &Path) -> io::Result<Option<InTheWay>> {
    let mut way: Vec<&Path> = path.ancestors().collect();
    way.reverse();
    for part in way {
        let what = match fs::symlink_metadata(part) {
            Ok(found) if found.is_symlink() => {
                format!("a link to {}", fs::read_link(part)?.display())
            }
            Ok(found) if part != path && !found.is_dir() => wrong(found.file_type()).into(),
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => break,
            Err(e) => return Err(e),
        };
        return Ok(Some(InTheWay {
            path: part.to_owned(),
            what,
        }));
    }
    Ok(None)
}

/// What to call something of this kind that stands in the wrong place.
fn wrong(kind: fs::FileType) -> &'static str {
    match (kind.is_dir(), kind.is_file()) {
        (true, _) => "a folder and not a file",
        (_, true) => "a file and not a folder",
        _ => "neither a file nor a folder",
    }
}

/// Remove the file `name` below `folder`, and nothing that a link on the way there leads to.
#[cfg(unix)]
pub(crate) fn remove_below(folder: &Path, name: &Path) -> io::Result<()> {
    use rustix::fs::{AtFlags, Mode, OFlags, open, openat, unlinkat};
    let real = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    // Each folder is opened from the one above it, so nobody can put a link in between.
    let mut at = open(folder, real, Mode::empty())?;
    let mut parts = name.components().peekable();
    while let Some(Component::Normal(part)) = parts.next() {
        if parts.peek().is_none() {
            return Ok(unlinkat(&at, part, AtFlags::empty())?);
        }
        at = openat(&at, part, real, Mode::empty())?;
    }
    Err(io::ErrorKind::InvalidInput.into())
}
#[cfg(not(unix))]
pub(crate) fn remove_below(folder: &Path, name: &Path) -> io::Result<()> {
    let path = folder.join(name);
    match in_the_way(&path, false)? {
        Some(found) => Err(io::Error::other(found.to_string())),
        None => fs::remove_file(path),
    }
}

/// What stands at `path` when that is not a real folder, or a real file when `folder` is false.
/// It is `None` when nothing is there.
pub(crate) fn in_the_way(path: &Path, folder: bool) -> io::Result<Option<InTheWay>> {
    let found = on_the_way(path)?;
    if found.is_some() {
        return Ok(found);
    }
    let kind = match fs::symlink_metadata(path) {
        Ok(found) => found.file_type(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let right = if folder {
        kind.is_dir()
    } else {
        kind.is_file()
    };
    Ok((!right).then(|| InTheWay {
        path: path.to_owned(),
        what: wrong(kind).into(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn what_stands_in_the_way_is_named_with_the_link_it_comes_through() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let at = |name: &str| root.join(name);
        fs::create_dir(at("real")).unwrap();
        fs::write(at("real/file"), "").unwrap();
        symlink(at("real"), at("link")).unwrap();
        symlink(at("nothing"), at("dangling")).unwrap();
        symlink("real/file", at("near")).unwrap();
        let found = |name: &str, folder| {
            in_the_way(&at(name), folder)
                .unwrap()
                .map(|found| (found.path, found.what))
        };
        for (name, folder) in [("real", true), ("real/file", false), ("new/one", true)] {
            assert_eq!(found(name, folder), None, "{name}");
        }
        let link = |name: &str, to: String| Some((at(name), format!("a link to {to}")));
        let real = at("real").display().to_string();
        assert_eq!(found("link", true), link("link", real.clone()));
        assert_eq!(found("link/file", false), link("link", real));
        let nothing = at("nothing").display().to_string();
        assert_eq!(found("dangling", true), link("dangling", nothing.clone()));
        assert_eq!(found("dangling/new", true), link("dangling", nothing));
        assert_eq!(found("near", false), link("near", "real/file".into()));
        let other = |name: &str, what: &str| Some((at(name), what.to_owned()));
        assert_eq!(
            found("real", false),
            other("real", "a folder and not a file")
        );
        assert_eq!(
            found("real/file", true),
            other("real/file", "a file and not a folder")
        );
        assert_eq!(
            found("real/file/below", false),
            other("real/file", "a file and not a folder")
        );
        assert!(open_own(&at("near"), OpenOptions::new().write(true)).is_err());
        assert!(open_own(&at("real/file"), OpenOptions::new().write(true)).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_file_is_removed_only_when_no_link_leads_to_it() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let (folder, outside) = (temp.path().join("folder"), temp.path().join("outside"));
        for at in [&folder, &outside] {
            fs::create_dir_all(at.join("a/b")).unwrap();
            fs::write(at.join("a/b/file"), "").unwrap();
            fs::write(at.join("file"), "").unwrap();
        }
        symlink(&outside, folder.join("whole")).unwrap();
        symlink(outside.join("a"), folder.join("a/up")).unwrap();
        symlink(&folder, temp.path().join("link")).unwrap();
        let remove = |at: &Path, name: &str| remove_below(at, Path::new(name)).is_ok();
        for name in [
            "whole/file",
            "a/up/b/file",
            "../outside/file",
            "a/b",
            "no",
            "",
        ] {
            assert!(!remove(&folder, name), "{name}");
        }
        assert!(!remove(&temp.path().join("link"), "file"));
        assert!(outside.join("a/b/file").exists() && folder.join("a/b/file").exists());
        assert!(remove(&folder, "file") && remove(&folder, "a/b/file"));
        assert!(!folder.join("a/b/file").exists() && !folder.join("file").exists());
        // The link itself is no way to anywhere.
        assert!(remove(&folder, "whole") && outside.join("a").exists());
    }

    #[cfg(unix)]
    #[test]
    fn named_pipe_open_does_not_wait_for_a_writer() {
        let temp = tempfile::tempdir().unwrap();
        let pipe = temp.path().join("input.pipe");
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );

        let file = open_read_only(&pipe).unwrap();
        assert!(!file.metadata().unwrap().is_file());
    }
}
