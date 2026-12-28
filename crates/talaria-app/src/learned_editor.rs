//! The external editor for a learned skill or memory.
//!
//! The text is about the person, so its file stands in a private folder of Talaria's own, never in
//! the temporary folder that every program shares, and the folder goes when the editor ends. What
//! the editor saved comes back in every case, also when the editor failed after it.

use std::{
    fs::{self, File},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

use talaria_core::memory::{LearnedEdit, LearnedKind, LearnedText};

use crate::profiles_editor::{create_private, read_back};

/// The most that comes back from an editor. Hermes itself takes far less.
const MAX_BYTES: usize = 8 * 1024 * 1024;
/// The folder inside Talaria's own that holds the folders of open editors.
const FOLDER: &str = "editing";
/// A folder without an owner is a leftover only once it is older than this.
const LEFTOVER: Duration = Duration::from_secs(60);

/// A private folder for one text. It is removed with everything in it when this value goes.
#[derive(Debug)]
pub struct EditFolder {
    path: PathBuf,
    /// Held as long as the folder is in use, so another Talaria does not take it for a leftover.
    _lock: File,
}

impl EditFolder {
    /// Create one in `home`, the person's home folder.
    pub fn create(home: &Path) -> io::Result<Self> {
        let parent = private_folder(home)?;
        let mut random = [0; 8];
        getrandom::fill(&mut random).map_err(|_| io::Error::other("no randomness"))?;
        let name: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let path = parent.join(name);
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        let lock = match File::open(&path) {
            Ok(lock) => lock,
            Err(error) => {
                let _ = fs::remove_dir(&path);
                return Err(error);
            }
        };
        // Where a file system knows no locks, the sweep finds none to take and removes nothing.
        let _ = lock.try_lock();
        Ok(Self { path, _lock: lock })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for EditFolder {
    fn drop(&mut self) {
        // An editor that is still open can write its own files while they are removed.
        for _ in 0..5 {
            match fs::remove_dir_all(&self.path) {
                Ok(()) => return,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return,
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }
}

/// `~/.talaria/editing`, which only its owner can enter.
fn private_folder(home: &Path) -> io::Result<PathBuf> {
    let mut path = home.to_path_buf();
    for name in [".talaria", FOLDER] {
        path.push(name);
        match fs::DirBuilder::new().mode(0o700).create(&path) {
            Err(error) if error.kind() != io::ErrorKind::AlreadyExists => return Err(error),
            _ => {}
        }
    }
    let found = fs::symlink_metadata(&path)?;
    if !found.is_dir()
        || found.mode() & 0o077 != 0
        || found.uid() != rustix::process::getuid().as_raw()
    {
        return Err(io::Error::other("the folder is not private"));
    }
    Ok(path)
}

/// Remove what a Talaria that was killed left behind. A folder in use is locked, and stays.
pub fn sweep(home: &Path) {
    let Ok(folders) = fs::read_dir(home.join(".talaria").join(FOLDER)) else {
        return;
    };
    for folder in folders.flatten() {
        let path = folder.path();
        // A new folder is locked a moment after it is made.
        let old = fs::symlink_metadata(&path).is_ok_and(|found| {
            found.is_dir()
                && found
                    .modified()
                    .ok()
                    .and_then(|at| at.elapsed().ok())
                    .is_some_and(|age| age > LEFTOVER)
        });
        if old && File::open(&path).is_ok_and(|lock| lock.try_lock().is_ok()) {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

/// Run the editor on a text in `folder` and return what it saved.
#[must_use]
pub fn edit_learned(argv: &[String], text: &str, kind: LearnedKind, folder: &Path) -> LearnedEdit {
    let failed = |said: &str| LearnedEdit::Failed {
        said: format!("{said} Nothing was sent."),
        left: None,
    };
    let path = folder.join(kind.file());
    if create_private(&path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .is_err()
    {
        return failed("Could not write a private file for the editor.");
    }
    // The command is started directly from its argument list. No shell reads any of it.
    let status = argv
        .first()
        .filter(|command| !command.is_empty())
        .and_then(|command| {
            Command::new(command)
                .args(argv.get(1..).unwrap_or_default())
                .arg(&path)
                .current_dir(folder)
                .stdin(Stdio::inherit())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit())
                .status()
                .ok()
        });
    let Some(status) = status else {
        return failed("Could not start the editor.");
    };
    let ended = status.success();
    let Ok(bytes) = read_back(&path, MAX_BYTES) else {
        return failed(if ended {
            "The edited file could not be read."
        } else {
            "The editor ended with an error."
        });
    };
    if bytes.len() > MAX_BYTES {
        return failed("The edited file is larger than 8 MiB.");
    }
    if bytes == text.as_bytes() {
        return if ended {
            LearnedEdit::Unchanged
        } else {
            failed("The editor ended with an error.")
        };
    }
    match String::from_utf8(bytes) {
        Ok(edited) if ended => LearnedEdit::Changed(LearnedText::new(edited)),
        Ok(edited) => LearnedEdit::Failed {
            said: "The editor ended with an error after it saved the file.".into(),
            left: Some(LearnedText::new(edited)),
        },
        Err(error) => LearnedEdit::Failed {
            said: "The edited file is not UTF-8 text. What could not be read shows as \u{fffd}."
                .into(),
            left: Some(LearnedText::new(
                String::from_utf8_lossy(error.as_bytes()).into_owned(),
            )),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs::FileTimes, os::unix::fs::PermissionsExt, time::SystemTime};

    const TEXT: &str = "Sam likes tea.";

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn sh(script: &str) -> Vec<String> {
        // The path of the file arrives as `$0`.
        ["/bin/sh", "-c", script].map(str::to_owned).to_vec()
    }

    fn edit(home: &Path, script: &str) -> LearnedEdit {
        let folder = EditFolder::create(home).unwrap();
        edit_learned(&sh(script), TEXT, LearnedKind::Profile, folder.path())
    }

    fn left(home: &Path) -> usize {
        fs::read_dir(home.join(".talaria/editing")).unwrap().count()
    }

    #[test]
    fn the_file_is_private_stands_outside_the_temporary_folder_and_goes_afterwards() {
        let home = tempfile::tempdir().unwrap();
        let log = home.path().join("log");
        let result = edit(
            home.path(),
            &format!(
                "echo \"$0\" > '{0}'; ls -l \"$0\" | cut -c1-10 >> '{0}'; pwd >> '{0}'; \
                 cp \"$0\" \"$0.bak\"; printf 'Sam likes coffee.  \\n\\n' > \"$0\"",
                log.display()
            ),
        );
        assert_eq!(
            result,
            LearnedEdit::Changed("Sam likes coffee.  \n\n".into()),
            "the text comes back as it was saved"
        );
        let seen = fs::read_to_string(&log).unwrap();
        let seen: Vec<_> = seen.lines().collect();
        let folder = home.path().join(".talaria/editing");
        assert!(Path::new(seen[0]).starts_with(&folder) && seen[0].ends_with("/USER.md"));
        assert_eq!(seen[1], "-rw-------");
        assert!(seen[2].contains("/.talaria/editing/"), "{seen:?}");
        assert_eq!(mode(&folder), 0o700);
        // Also what the editor put beside the file is gone.
        assert_eq!(left(home.path()), 0);
    }

    #[test]
    fn an_editor_that_fails_after_it_saved_loses_no_words() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(edit(home.path(), "true"), LearnedEdit::Unchanged);
        assert_eq!(
            edit(home.path(), "printf 'new words' > \"$0\"; exit 3"),
            LearnedEdit::Failed {
                said: "The editor ended with an error after it saved the file.".into(),
                left: Some("new words".into()),
            }
        );
        for script in ["exit 3", "rm \"$0\"", "rm \"$0\"; ln -s /etc/passwd \"$0\""] {
            assert!(
                matches!(
                    edit(home.path(), script),
                    LearnedEdit::Failed { left: None, .. }
                ),
                "{script}"
            );
        }
        let LearnedEdit::Failed {
            left: Some(text), ..
        } = edit(home.path(), "printf 'tea \\377 cup' > \"$0\"")
        else {
            panic!("a file that is not UTF-8 comes back as far as it can be read");
        };
        assert_eq!(text.as_str(), "tea \u{fffd} cup");
        assert_eq!(left(home.path()), 0);
    }

    #[test]
    fn a_missing_editor_and_a_shared_folder_are_refused() {
        let home = tempfile::tempdir().unwrap();
        let folder = EditFolder::create(home.path()).unwrap();
        for argv in [
            vec![],
            vec![String::new()],
            vec!["/nonexistent/editor".into()],
        ] {
            let _ = fs::remove_file(folder.path().join("SKILL.md"));
            assert!(matches!(
                edit_learned(&argv, TEXT, LearnedKind::Skill, folder.path()),
                LearnedEdit::Failed { left: None, .. }
            ));
        }
        drop(folder);
        let shared = home.path().join(".talaria/editing");
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(EditFolder::create(home.path()).is_err());
    }

    #[test]
    fn a_leftover_is_swept_and_a_folder_in_use_is_not() {
        let home = tempfile::tempdir().unwrap();
        let old = |path: &Path| {
            let hour = SystemTime::now() - Duration::from_secs(3_600);
            File::open(path)
                .unwrap()
                .set_times(FileTimes::new().set_modified(hour))
                .unwrap();
        };
        let used = EditFolder::create(home.path()).unwrap();
        fs::write(used.path().join("USER.md"), TEXT).unwrap();
        old(used.path());
        let folder = home.path().join(".talaria/editing");
        let (killed, new) = (folder.join("killed"), folder.join("new"));
        for path in [&killed, &new] {
            fs::create_dir(path).unwrap();
            fs::write(path.join("USER.md"), TEXT).unwrap();
        }
        old(&killed);
        sweep(home.path());
        assert!(used.path().exists() && new.exists() && !killed.exists());
        sweep(&home.path().join("nowhere"));
    }
}
