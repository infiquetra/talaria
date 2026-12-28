//! The raw external editor for one piece of text: a profile's soul, or a field of a Hyper plan.
//! Terminal hand-off belongs to the application loop.

use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path};
use std::process::{Command, Stdio};

use rustix::fs::{Mode, OFlags};

pub use talaria_core::profiles::RawEdit;

/// The largest soul text the editor opens.
pub const MAX_SOUL_BYTES: usize = 262_144;

/// What each failure says. The soul editor keeps the wording it has always had.
struct Words {
    too_large: String,
    private: String,
    write: String,
    start: String,
    exited: String,
    unreadable: String,
    oversize: String,
    not_utf8: String,
}

/// Run the editor on exact soul text in a private directory, always removing its file.
pub fn edit_text_raw(
    argv: &[String],
    text: &str,
    cwd: &Path,
    tmp_dir: &Path,
    max_bytes: usize,
) -> RawEdit {
    let exited = "The editor exited with an error; nothing was sent.";
    let words = Words {
        too_large: format!(
            "This soul file is too large to edit here ({} KiB).",
            text.len() / 1024
        ),
        private: "Could not create a private file for the soul editor; nothing was sent.".into(),
        write: "Could not write the soul editor file; nothing was sent.".into(),
        start: exited.into(),
        exited: exited.into(),
        unreadable: "The edited soul could not be read; nothing was sent.".into(),
        oversize: "The edited soul is larger than 256 KiB; nothing was sent.".into(),
        not_utf8: "The edited soul is not UTF-8 text; nothing was sent.".into(),
    };
    edit(argv, text, cwd, tmp_dir, "SOUL.md", &words, max_bytes)
}

/// Run the editor on exact text in a private directory, always removing its file.
///
/// `filename` is the fixed name the editor sees; it must be one plain file name, and callers
/// never build it from the text's own identifiers. `noun` names the text in failure messages
/// ("prompt"), and the size limit in them comes from `max_bytes`. A failure leaves the
/// caller's text as it was.
pub fn edit_text_raw_named(
    argv: &[String],
    text: &str,
    cwd: &Path,
    tmp_dir: &Path,
    filename: &str,
    noun: &str,
    max_bytes: usize,
) -> RawEdit {
    let limit = size_text(max_bytes);
    let kept = format!("the {noun} is unchanged");
    let words = Words {
        too_large: format!("This {noun} is too large to edit here (more than {limit})."),
        private: format!("Could not create a private file for the {noun} editor; {kept}."),
        write: format!("Could not write the {noun} editor file; {kept}."),
        start: format!("Could not start the editor; {kept}."),
        exited: format!("The editor exited with an error; {kept}."),
        unreadable: format!("The edited {noun} could not be read; {kept}."),
        oversize: format!("The edited {noun} is larger than {limit}; {kept}."),
        not_utf8: format!("The edited {noun} is not UTF-8 text; {kept}."),
    };
    edit(argv, text, cwd, tmp_dir, filename, &words, max_bytes)
}

fn size_text(bytes: usize) -> String {
    const MIB: usize = 1024 * 1024;
    if bytes >= MIB && bytes.is_multiple_of(MIB) {
        format!("{} MiB", bytes / MIB)
    } else {
        format!("{} KiB", bytes / 1024)
    }
}

fn edit(
    argv: &[String],
    text: &str,
    cwd: &Path,
    tmp_dir: &Path,
    filename: &str,
    words: &Words,
    max_bytes: usize,
) -> RawEdit {
    if text.len() > max_bytes {
        return RawEdit::Failed(words.too_large.clone());
    }
    // The folder must be a real directory only its owner can enter, and the editor must start
    // inside it: never in the workspace, where it could load a project's own editor settings.
    let private = std::fs::symlink_metadata(tmp_dir)
        .is_ok_and(|metadata| metadata.is_dir() && metadata.permissions().mode() & 0o777 == 0o700);
    let plain_name = matches!(
        Path::new(filename)
            .components()
            .collect::<Vec<_>>()
            .as_slice(),
        [Component::Normal(_)]
    );
    if !private || !plain_name || cwd != tmp_dir {
        return RawEdit::Failed(words.private.clone());
    }
    let path = tmp_dir.join(filename);
    let Ok(mut file) = create_private(&path) else {
        return RawEdit::Failed(words.private.clone());
    };
    // Named cleanup is installed only after creation, so an existing file is never removed.
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let _cleanup = Cleanup(path.clone());
    if file
        .write_all(text.as_bytes())
        .and_then(|()| file.flush())
        .is_err()
    {
        return RawEdit::Failed(words.write.clone());
    }
    drop(file);
    // The command is started directly from its argument list. No shell reads any of it.
    let Some(status) = argv
        .first()
        .filter(|command| !command.is_empty())
        .and_then(|command| {
            Command::new(command)
                .args(&argv[1..])
                .arg(&path)
                .current_dir(cwd)
                .stdin(Stdio::inherit())
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit())
                .status()
                .ok()
        })
    else {
        return RawEdit::Failed(words.start.clone());
    };
    if !status.success() {
        return RawEdit::Failed(words.exited.clone());
    }
    let Ok(bytes) = read_back(&path, max_bytes) else {
        return RawEdit::Failed(words.unreadable.clone());
    };
    if bytes.len() > max_bytes {
        return RawEdit::Failed(words.oversize.clone());
    }
    match String::from_utf8(bytes) {
        Err(_) => RawEdit::Failed(words.not_utf8.clone()),
        Ok(edited) if edited == text => RawEdit::Unchanged,
        Ok(edited) => RawEdit::Changed(edited),
    }
}

/// Create a file that only its owner can read. `create_new` refuses an existing file or symbolic
/// link, so nothing is ever overwritten.
pub(crate) fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// Read what an editor left, and one byte more than `max_bytes` when it is longer than that.
///
/// The editor ran with the operator's rights and may have replaced the file. Only a regular file
/// at this exact name is read: a symbolic link is refused, never followed, and a pipe cannot
/// block the open.
pub(crate) fn read_back(path: &Path, max_bytes: usize) -> std::io::Result<Vec<u8>> {
    let reader = std::fs::File::from(rustix::fs::open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )?);
    if !reader.metadata()?.is_file() {
        return Err(std::io::Error::other(
            "the edited file is not a regular file",
        ));
    }
    let mut bytes = Vec::new();
    reader
        .take(
            u64::try_from(max_bytes)
                .unwrap_or(u64::MAX)
                .saturating_add(1),
        )
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const LIMIT: usize = 1024 * 1024;

    /// A stand-in editor: a shell script that receives the file path as `$1`.
    fn script(dir: &Path, name: &str, body: &str) -> Vec<String> {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        vec![path.to_str().unwrap().to_owned()]
    }

    fn private_dir() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    fn entries(dir: &Path) -> Vec<PathBuf> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        entries
    }

    fn named(argv: &[String], text: &str, dir: &Path) -> RawEdit {
        edit_text_raw_named(argv, text, dir, dir, "PROMPT.md", "prompt", LIMIT)
    }

    fn failure(result: RawEdit) -> String {
        match result {
            RawEdit::Failed(message) => message,
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    #[test]
    fn soul_editor_keeps_its_file_name_results_and_wording() {
        let scripts = tempfile::tempdir().unwrap();
        let log = scripts.path().join("log");
        let dir = private_dir();
        let edit = script(
            scripts.path(),
            "edit",
            &format!(
                "printf '%s' \"$1\" > '{}'\nprintf '  new soul\\n' > \"$1\"",
                log.display()
            ),
        );
        let soul = |argv: &[String], text: &str, limit| {
            edit_text_raw(argv, text, dir.path(), dir.path(), limit)
        };

        assert_eq!(
            soul(&edit, "old soul", MAX_SOUL_BYTES),
            RawEdit::Changed("  new soul\n".into()),
            "the edited text comes back exactly, untrimmed"
        );
        assert_eq!(
            PathBuf::from(std::fs::read_to_string(&log).unwrap()),
            dir.path().join("SOUL.md")
        );
        assert!(entries(dir.path()).is_empty(), "the soul file is removed");

        let keep = script(scripts.path(), "keep", "true");
        assert_eq!(soul(&keep, "old soul", MAX_SOUL_BYTES), RawEdit::Unchanged);

        let fail = script(scripts.path(), "fail", "exit 1");
        let exited = "The editor exited with an error; nothing was sent.";
        assert_eq!(failure(soul(&fail, "old soul", MAX_SOUL_BYTES)), exited);
        assert_eq!(
            failure(soul(&["/nonexistent/editor".into()], "old", MAX_SOUL_BYTES)),
            exited,
            "the soul editor reports a failed start in the same words"
        );
        assert_eq!(failure(soul(&[], "old", MAX_SOUL_BYTES)), exited);

        assert_eq!(
            failure(soul(&edit, &"x".repeat(4096), 2048)),
            "This soul file is too large to edit here (4 KiB)."
        );
        let grow = script(scripts.path(), "grow", "printf 'much longer text' > \"$1\"");
        assert_eq!(
            failure(soul(&grow, "old", 8)),
            "The edited soul is larger than 256 KiB; nothing was sent."
        );
        let binary = script(scripts.path(), "binary", "printf '\\377\\376' > \"$1\"");
        assert_eq!(
            failure(soul(&binary, "old", MAX_SOUL_BYTES)),
            "The edited soul is not UTF-8 text; nothing was sent."
        );
        let gone = script(scripts.path(), "gone", "rm \"$1\"");
        assert_eq!(
            failure(soul(&gone, "old", MAX_SOUL_BYTES)),
            "The edited soul could not be read; nothing was sent."
        );

        let shared = tempfile::tempdir().unwrap();
        std::fs::set_permissions(shared.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            failure(edit_text_raw(
                &edit,
                "old",
                shared.path(),
                shared.path(),
                MAX_SOUL_BYTES
            )),
            "Could not create a private file for the soul editor; nothing was sent."
        );
        assert!(entries(dir.path()).is_empty());
    }

    #[test]
    fn named_editor_runs_in_a_private_folder_on_a_private_fixed_file() {
        let scripts = tempfile::tempdir().unwrap();
        let log = scripts.path().join("log");
        let dir = private_dir();
        let edit = script(
            scripts.path(),
            "edit",
            &format!(
                "printf '%s\\n%s\\n' \"$1\" \"$(pwd -P)\" > '{log}'\n\
                 stat -c '%a' \"$1\" >> '{log}' 2>/dev/null || stat -f '%Lp' \"$1\" >> '{log}'\n\
                 cat \"$1\" >> '{log}'\nprintf 'edited' > \"$1\"",
                log = log.display()
            ),
        );
        assert_eq!(
            named(&edit, "original", dir.path()),
            RawEdit::Changed("edited".into())
        );
        let logged = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = logged.lines().collect();
        assert_eq!(Path::new(lines[0]), dir.path().join("PROMPT.md"));
        assert_eq!(
            Path::new(lines[1]),
            std::fs::canonicalize(dir.path()).unwrap(),
            "the editor starts inside the private folder"
        );
        assert_eq!(lines[2], "600", "only the owner can read the file");
        assert_eq!(lines[3], "original", "the editor opens the exact text");
        assert!(entries(dir.path()).is_empty(), "the file is removed");

        let keep = script(scripts.path(), "keep", "true");
        assert_eq!(named(&keep, "original", dir.path()), RawEdit::Unchanged);
        assert!(entries(dir.path()).is_empty());
    }

    #[test]
    fn named_editor_refuses_an_unsafe_folder_name_or_start_directory() {
        let scripts = tempfile::tempdir().unwrap();
        let ran = scripts.path().join("ran");
        let edit = script(
            scripts.path(),
            "edit",
            &format!("touch '{}'", ran.display()),
        );
        let dir = private_dir();
        let refused = "Could not create a private file for the prompt editor; \
                       the prompt is unchanged.";

        for mode in [0o755, 0o750, 0o701, 0o770] {
            let shared = tempfile::tempdir().unwrap();
            std::fs::set_permissions(shared.path(), std::fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(failure(named(&edit, "text", shared.path())), refused);
            assert!(entries(shared.path()).is_empty(), "{mode:o}");
        }

        // A symbolic link to a private folder is not that folder.
        let links = tempfile::tempdir().unwrap();
        let link = links.path().join("link");
        std::os::unix::fs::symlink(dir.path(), &link).unwrap();
        assert_eq!(failure(named(&edit, "text", &link)), refused);

        // The editor must start in the private folder, never anywhere else.
        assert_eq!(
            failure(edit_text_raw_named(
                &edit,
                "text",
                scripts.path(),
                dir.path(),
                "PROMPT.md",
                "prompt",
                LIMIT
            )),
            refused
        );

        // The file name is one plain name: nothing can step out of the folder.
        for name in [
            "../PROMPT.md",
            "sub/PROMPT.md",
            "/tmp/PROMPT.md",
            "",
            ".",
            "..",
        ] {
            assert_eq!(
                failure(edit_text_raw_named(
                    &edit,
                    "text",
                    dir.path(),
                    dir.path(),
                    name,
                    "prompt",
                    LIMIT
                )),
                refused,
                "{name:?}"
            );
        }

        // An existing file is neither overwritten nor removed.
        let existing = dir.path().join("PROMPT.md");
        std::fs::write(&existing, "someone else's file").unwrap();
        assert_eq!(failure(named(&edit, "text", dir.path())), refused);
        assert_eq!(
            std::fs::read_to_string(&existing).unwrap(),
            "someone else's file"
        );
        std::fs::remove_file(&existing).unwrap();

        // Nor is a symbolic link at that name followed when the file is created.
        let target = scripts.path().join("target");
        std::os::unix::fs::symlink(&target, &existing).unwrap();
        assert_eq!(failure(named(&edit, "text", dir.path())), refused);
        assert!(!target.exists(), "the link's target was never created");

        assert!(!ran.exists(), "no refused hand-off started the editor");
    }

    #[test]
    fn named_editor_never_follows_a_link_or_reads_a_non_file_on_the_way_back() {
        let scripts = tempfile::tempdir().unwrap();
        let secret = scripts.path().join("secret");
        std::fs::write(&secret, "do not read me").unwrap();
        let dir = private_dir();
        let unreadable = "The edited prompt could not be read; the prompt is unchanged.";

        let link = script(
            scripts.path(),
            "link",
            &format!("rm \"$1\"\nln -s '{}' \"$1\"", secret.display()),
        );
        assert_eq!(failure(named(&link, "text", dir.path())), unreadable);
        assert!(
            entries(dir.path()).is_empty(),
            "the link is removed, not followed"
        );
        assert_eq!(std::fs::read_to_string(&secret).unwrap(), "do not read me");

        let folder = script(scripts.path(), "folder", "rm \"$1\"\nmkdir \"$1\"");
        assert_eq!(failure(named(&folder, "text", dir.path())), unreadable);
        std::fs::remove_dir(dir.path().join("PROMPT.md")).unwrap();

        // A pipe with no writer must not hang the read.
        let pipe = script(scripts.path(), "pipe", "rm \"$1\"\nmkfifo \"$1\"");
        assert_eq!(failure(named(&pipe, "text", dir.path())), unreadable);
        assert!(entries(dir.path()).is_empty());

        let gone = script(scripts.path(), "gone", "rm \"$1\"");
        assert_eq!(failure(named(&gone, "text", dir.path())), unreadable);
    }

    #[test]
    fn named_editor_reports_each_failure_in_its_own_words_and_cleans_up() {
        let scripts = tempfile::tempdir().unwrap();
        let dir = private_dir();
        let kept = "the prompt is unchanged.";

        let half = script(
            scripts.path(),
            "half",
            "printf 'half-finished' > \"$1\"\nexit 3",
        );
        assert_eq!(
            failure(named(&half, "text", dir.path())),
            format!("The editor exited with an error; {kept}")
        );
        assert!(
            entries(dir.path()).is_empty(),
            "a failed edit is removed too"
        );

        for argv in [
            vec!["/nonexistent/editor".to_owned()],
            vec![String::new()],
            vec![],
        ] {
            assert_eq!(
                failure(named(&argv, "text", dir.path())),
                format!("Could not start the editor; {kept}"),
                "{argv:?}"
            );
            assert!(entries(dir.path()).is_empty());
        }

        let small = |argv: &[String], text: &str, limit| {
            edit_text_raw_named(
                argv,
                text,
                dir.path(),
                dir.path(),
                "PROMPT.md",
                "prompt",
                limit,
            )
        };
        let grow = script(
            scripts.path(),
            "grow",
            "head -c 5000 /dev/zero | tr '\\0' 'x' > \"$1\"",
        );
        assert_eq!(
            failure(small(&grow, "old", 4096)),
            format!("The edited prompt is larger than 4 KiB; {kept}"),
            "the limit in the message comes from the limit in force"
        );
        assert_eq!(
            small(&grow, "old", 5000),
            RawEdit::Changed("x".repeat(5000)),
            "text of exactly the limit is accepted"
        );
        assert_eq!(
            failure(small(&grow, &"y".repeat(LIMIT + 1), LIMIT)),
            "This prompt is too large to edit here (more than 1 MiB)."
        );

        let binary = script(scripts.path(), "binary", "printf '\\377\\376' > \"$1\"");
        assert_eq!(
            failure(named(&binary, "text", dir.path())),
            format!("The edited prompt is not UTF-8 text; {kept}")
        );
        assert!(entries(dir.path()).is_empty());
    }
}
