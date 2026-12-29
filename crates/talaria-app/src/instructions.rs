//! The instruction files of a session on the disk: which there are before Hermes has read any,
//! whether a chosen one may be opened, and the editor that opens it.
//!
//! The path of a file comes from the gateway, and a name in a project can lead anywhere. So a file
//! is looked at before it is opened, and once more in the moment before the editor starts. Without
//! a question only a regular file with a known name opens, that Hermes named for this session and
//! that is in the project or directly in the folder of this profile. A key file never opens.

use std::fs::Metadata;
use std::io::Read as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use hermes_client::Client;
use talaria_core::context::breakdown::Breakdown;
use talaria_core::instructions::{
    Choice, Edited, Files, InstructionFile, NEW_FILE, Place, Question, Reason, Standing, Target,
    Verdict, is_known_name,
};
use talaria_core::text::is_neutralized;

use crate::comforts::editor::{review_file_args, run_editor};
use crate::context::{ContextService, ContextTimeouts};

/// The most rows of a list. Hermes names a handful.
const MOST: usize = 200;
/// The most of a file that is compared as text; a longer one by its size and its time.
const COMPARED: u64 = 8 * 1024 * 1024;

/// The folders that a look needs. They are read when the look starts.
#[derive(Clone)]
pub struct Folders {
    /// The folder of the session.
    pub session: Option<PathBuf>,
    /// The folder of the person.
    pub home: Option<PathBuf>,
    /// The folder of Hermes for this profile.
    pub hermes: PathBuf,
    /// Whether all of these are on this computer.
    pub place: Place,
}

/// The folder of Hermes for one profile.
#[must_use]
pub fn hermes_folder(root: &Path, profile: &str) -> PathBuf {
    match profile {
        "" | "default" => root.to_owned(),
        name => root.join("profiles").join(name),
    }
}

/// Ask Hermes for the files of a session. Before its first message Hermes has none, and then the
/// disk is read for those it will find.
///
/// # Errors
/// One line that says why the list can't be shown.
pub async fn read(client: Client, session_id: &str, folders: Folders) -> Result<Files, String> {
    let service = ContextService::new(client, ContextTimeouts::default());
    let result = service.breakdown(session_id).await.map_err(|error| {
        format!(
            "Hermes did not list the instruction files: {}.",
            error.short()
        )
    })?;
    let is_read = !Breakdown::from_result(&result).is_prebuild();
    let is_here = folders.place == Place::Here;
    let named = Breakdown::from_result(&result).files.into_iter();
    let files: Vec<InstructionFile> = named
        .zip(result.context_files)
        .take(MOST)
        .map(|(file, source)| InstructionFile {
            label: file.label,
            path: is_here.then_some(source.path),
            tokens: Some(file.est_tokens),
            standing: Standing::Known(file.status),
        })
        .collect();
    if !is_here {
        return Ok(Files {
            place: Place::Remote,
            is_read,
            files,
            can_create: false,
        });
    }
    tokio::task::spawn_blocking(move || complete(files, is_read, &folders))
        .await
        .map_err(|_| "The folder of this session could not be read.".to_owned())
}

fn complete(mut files: Vec<InstructionFile>, is_read: bool, folders: &Folders) -> Files {
    let session = folders
        .session
        .as_deref()
        .and_then(|folder| folder.canonicalize().ok())
        .filter(|folder| folder.is_dir());
    if let Some(session) = session.as_deref()
        && !is_read
        && files.is_empty()
    {
        files = found(session);
    }
    let is_of_the_project = |file: &InstructionFile| {
        let folder = file
            .path
            .as_deref()
            .and_then(|path| Path::new(path).parent());
        folder.is_some_and(|folder| !is_same_folder(folder, &folders.hermes))
    };
    let can_create = !files.iter().any(is_of_the_project)
        && session.is_some_and(|session| is_free(&session.join(NEW_FILE)));
    Files {
        place: Place::Here,
        is_read,
        files,
        can_create,
    }
}

fn is_same_folder(one: &Path, other: &Path) -> bool {
    one == other
        || matches!((one.canonicalize(), other.canonicalize()), (Ok(one), Ok(other)) if one == other)
}

fn is_free(path: &Path) -> bool {
    path.symlink_metadata()
        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

/// The nearest folder at or above `folder` that holds a Git repository, as Hermes looks for it.
fn git_root(folder: &Path) -> Option<&Path> {
    folder
        .ancestors()
        .find(|folder| folder.join(".git").symlink_metadata().is_ok())
}

/// The files that Hermes looks for from `folder`, which is a real path, in its order.
fn found(folder: &Path) -> Vec<InstructionFile> {
    let root = git_root(folder).unwrap_or(folder);
    let up: Vec<&Path> = folder
        .ancestors()
        .take_while(|above| above.starts_with(root))
        .collect();
    let mut paths: Vec<PathBuf> = Vec::new();
    let own = [".hermes.md", "HERMES.md"];
    let nearest = up
        .iter()
        .flat_map(|above| own.map(|name| above.join(name)))
        .find(|path| path.is_file());
    paths.extend(nearest);
    // Of each folder the first that has text counts. Empty ones before it are listed too.
    let first_with_text = |folder: &Path, names: &[&str], paths: &mut Vec<PathBuf>| {
        for name in names {
            let path = folder.join(name);
            if path.symlink_metadata().is_err() {
                continue;
            }
            let has_text = path.metadata().is_ok_and(|meta| meta.len() > 0);
            paths.push(path);
            if has_text {
                break;
            }
        }
    };
    for above in up.iter().rev() {
        let names = ["AGENTS.override.md", "AGENTS.md", "agents.md"];
        first_with_text(above, &names, &mut paths);
    }
    first_with_text(folder, &["CLAUDE.md", "claude.md"], &mut paths);
    first_with_text(folder, &[".cursorrules"], &mut paths);
    let mut rules: Vec<PathBuf> = std::fs::read_dir(folder.join(".cursor/rules"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|end| end == "mdc"))
        .take(MOST)
        .collect();
    rules.sort();
    paths.extend(rules);

    let mut seen = Vec::new();
    paths
        .into_iter()
        .filter(|path| {
            // A disk that ignores capital letters gives one file for two of the names.
            let same = path.symlink_metadata().ok().map(|meta| identity(&meta));
            let is_new = same.is_some() && !seen.contains(&same);
            seen.push(same);
            is_new
        })
        .take(MOST)
        .filter_map(|path| {
            Some(InstructionFile {
                label: label(&path, folder)?,
                path: Some(path.to_str()?.to_owned()),
                tokens: None,
                standing: Standing::NotReadYet,
            })
        })
        .collect()
}

/// The path from the session's folder, as Hermes labels a file.
fn label(path: &Path, folder: &Path) -> Option<String> {
    let mut up = String::new();
    for above in folder.ancestors() {
        if let Ok(rest) = path.strip_prefix(above) {
            return Some(format!("{up}{}", rest.to_str()?));
        }
        up.push_str("../");
    }
    None
}

fn identity(meta: &Metadata) -> (u64, u64) {
    (meta.dev(), meta.ino())
}

/// Look at a chosen row on the disk.
#[must_use]
pub fn check(choice: &Choice, folders: &Folders) -> Verdict {
    if folders.place == Place::Remote {
        return Verdict::Refuse("This file is on the machine of the gateway.".to_owned());
    }
    match choice {
        Choice::Create => check_new(folders),
        Choice::File {
            name,
            path,
            is_named,
        } => check_file(name, path, *is_named, folders),
    }
}

fn check_new(folders: &Folders) -> Verdict {
    let folder = folders.session.as_deref();
    let Some(folder) = folder.and_then(|folder| folder.canonicalize().ok()) else {
        return Verdict::Refuse("The folder of this session is not there any more.".to_owned());
    };
    let path = folder.join(NEW_FILE);
    if has_unshowable(&path) {
        return Verdict::Refuse(unshowable(NEW_FILE));
    }
    if !is_free(&path) {
        return Verdict::Refuse(format!(
            "There is a file {NEW_FILE} now. Press r to see it."
        ));
    }
    Verdict::Ask(Question {
        reason: Reason::New,
        target: Target {
            path,
            name: NEW_FILE.to_owned(),
            identity: None,
        },
    })
}

fn unshowable(name: &str) -> String {
    format!("{name} was not opened: its folder has characters in its name that can't be shown.")
}

/// A question shows the whole path, so nothing in it may look like something else.
fn has_unshowable(path: &Path) -> bool {
    path.to_str()
        .is_none_or(|path| path.chars().any(is_neutralized))
}

fn check_file(name: &str, path: &str, is_named: bool, folders: &Folders) -> Verdict {
    let refuse = |why: &str| Verdict::Refuse(format!("{name} was not opened: {why}."));
    let given = Path::new(path);
    if !given.is_absolute() {
        return refuse("Hermes gave no whole path for it");
    }
    if has_unshowable(given) {
        return Verdict::Refuse(unshowable(name));
    }
    let Ok(listed) = given.symlink_metadata() else {
        return refuse("it is not there any more");
    };
    let Ok(real) = given.canonicalize() else {
        return refuse("it is a link that leads nowhere");
    };
    let Ok(meta) = real.symlink_metadata() else {
        return refuse("it is not there any more");
    };
    if !meta.is_file() {
        return refuse("it is not a regular file");
    }
    if has_unshowable(&real) {
        return Verdict::Refuse(unshowable(name));
    }
    if is_key_file(given, folders) || is_key_file(&real, folders) {
        return refuse("files with keys are never opened from here");
    }
    let is_link = listed.file_type().is_symlink();
    let reason = if is_link {
        Some(Reason::Link)
    } else if !is_in_place(&real, folders) {
        Some(Reason::Outside)
    } else if !has_known_name(&real, folders) {
        Some(Reason::OtherName)
    } else if meta.nlink() > 1 {
        Some(Reason::SecondName)
    } else if !is_named {
        Some(Reason::NotReadYet)
    } else {
        None
    };
    let target = Target {
        path: real,
        name: name.to_owned(),
        identity: Some(identity(&meta)),
    };
    match reason {
        None => Verdict::Open(target),
        Some(reason) => Verdict::Ask(Question { reason, target }),
    }
}

/// Whether a real path is in the project of the session, or directly in the folder of Hermes.
fn is_in_place(path: &Path, folders: &Folders) -> bool {
    let folder = path.parent();
    if folder.is_some_and(|folder| is_same_folder(folder, &folders.hermes)) {
        return true;
    }
    let Some(session) = folders
        .session
        .as_deref()
        .and_then(|folder| folder.canonicalize().ok())
    else {
        return false;
    };
    let root = git_root(&session).unwrap_or(&session);
    let home = folders
        .home
        .as_deref()
        .and_then(|home| home.canonicalize().ok());
    // A project that holds the whole home, or a disk, is no border. Only its own folder counts.
    if home.is_none_or(|home| home.starts_with(root)) {
        return folder == Some(session.as_path());
    }
    path.starts_with(root)
}

fn has_known_name(path: &Path, folders: &Folders) -> bool {
    let (Some(folder), Some(name)) = (
        path.parent(),
        path.file_name().and_then(|name| name.to_str()),
    ) else {
        return false;
    };
    is_known_name(name, folder) && (name != "SOUL.md" || is_same_folder(folder, &folders.hermes))
}

/// Whether a file holds keys, by its name or by a folder it is in. The names are those that Hermes
/// keeps from its own tools.
fn is_key_file(path: &Path, folders: &Folders) -> bool {
    const ANYWHERE: [&str; 4] = [".ssh", ".aws", ".gnupg", ".kube"];
    const AT_HOME: [&str; 5] = [
        ".docker",
        ".azure",
        ".codex",
        ".config/gh",
        ".config/gcloud",
    ];
    const OF_HERMES: [&str; 3] = ["mcp-tokens", "browser-profile", "vault"];
    const NAMES: [&str; 14] = [
        "auth.json",
        "auth.lock",
        ".netrc",
        "_netrc",
        ".pgpass",
        ".npmrc",
        ".pypirc",
        ".git-credentials",
        "credentials",
        "credentials.json",
        "google_token.json",
        "google_oauth.json",
        "google_client_secret.json",
        "google_oauth_pending.json",
    ];
    const ENDS: [&str; 6] = [".pem", ".key", ".p12", ".pfx", ".env", "_history"];
    const STARTS: [&str; 5] = [".env", "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];
    let (Some(name), Some(folder)) = (path.file_name(), path.parent()) else {
        return true;
    };
    let name = name.to_string_lossy().to_lowercase();
    let is_below = |top: Option<&Path>, names: &[&str]| {
        let top = top.and_then(|top| top.canonicalize().ok());
        top.is_some_and(|top| names.iter().any(|name| folder.starts_with(top.join(name))))
    };
    NAMES.contains(&name.as_str())
        || ENDS.iter().any(|end| name.ends_with(end))
        || STARTS.iter().any(|start| name.starts_with(start))
        || folder.components().any(|part| {
            let name = part.as_os_str().to_string_lossy().to_lowercase();
            ANYWHERE.contains(&name.as_str())
        })
        || is_below(folders.home.as_deref(), &AT_HOME)
        || is_below(Some(&folders.hermes), &OF_HERMES)
}

/// What a file held, to see afterwards whether that has changed. The text is compared and dropped.
#[derive(PartialEq, Eq)]
enum Content {
    None,
    Text(Vec<u8>),
    Long(u64, Option<SystemTime>),
}

fn content(path: &Path) -> std::io::Result<Content> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Content::None),
        Err(error) => return Err(error),
    };
    let meta = file.metadata()?;
    if meta.len() > COMPARED {
        return Ok(Content::Long(meta.len(), meta.modified().ok()));
    }
    let mut text = Vec::new();
    file.take(COMPARED).read_to_end(&mut text)?;
    Ok(Content::Text(text))
}

/// Open a file in the person's editor and wait for its end. It is the last argument of the editor,
/// and no shell reads it. The caller has released the terminal.
#[must_use]
pub fn edit(target: &Target, editor: &[String], template: &str) -> Edited {
    let name = &target.name;
    let failed = |said: String| Edited::Failed(said);
    let path = target.path.as_path();
    let is_the_same = match target.identity {
        None => is_free(path) && path.parent().is_some_and(is_real_folder),
        Some(known) => {
            path.symlink_metadata()
                .is_ok_and(|meta| meta.is_file() && identity(&meta) == known)
                && path.canonicalize().is_ok_and(|real| real == path)
        }
    };
    if !is_the_same {
        return failed(format!(
            "{name} was not opened: it has changed since Talaria looked at it."
        ));
    }
    let arguments = match review_file_args(editor, template, path, 1) {
        Ok(arguments) => arguments,
        Err(said) => return failed(said.to_owned()),
    };
    let Some((program, arguments)) = arguments.split_first() else {
        return failed("No editor is configured.".to_owned());
    };
    let Ok(before) = content(path) else {
        return failed(format!("{name} was not opened: it can't be read."));
    };
    if crate::comforts::suspend::catch_interrupts_while_released().is_err() {
        return failed("Could not prepare the editor.".to_owned());
    }
    let folder = path.parent().unwrap_or(Path::new("/"));
    let ended = run_editor(Command::new(program).args(arguments).current_dir(folder));
    let after = content(path);
    if after.as_ref().is_ok_and(|after| *after == Content::None) {
        return match (target.identity, ended) {
            // Nothing was saved, so there is nothing to say.
            (None, Ok(status)) if status.success() => Edited::Unchanged,
            (None, ended) => failed(editor_failure(ended)),
            (Some(_), _) => failed(format!("{name} is not there any more.")),
        };
    }
    // What was saved counts, also when the editor failed after it.
    if after.is_ok_and(|after| after != before) {
        return Edited::Changed;
    }
    match ended {
        Ok(status) if status.success() => Edited::Unchanged,
        ended => failed(editor_failure(ended)),
    }
}

fn is_real_folder(folder: &Path) -> bool {
    folder.canonicalize().is_ok_and(|real| real == folder)
}

fn editor_failure(ended: std::io::Result<std::process::ExitStatus>) -> String {
    match ended {
        Err(_) => "Could not start the editor. Check your editor settings.".to_owned(),
        Ok(status) => match status.code() {
            Some(code) => format!("The editor ended with status {code}. Nothing was changed."),
            None => "The editor was stopped. Nothing was changed.".to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    struct Disk {
        _temporary: tempfile::TempDir,
        root: PathBuf,
        folders: Folders,
    }

    /// A project with a folder `deep/er` in the home of a person, and the folder of Hermes.
    fn disk() -> Disk {
        let temporary = tempfile::tempdir().unwrap();
        // Folders of a Mac are often links.
        let root = temporary.path().canonicalize().unwrap();
        for folder in [
            "home/proj/.git",
            "home/proj/deep/er",
            "home/.hermes",
            "else",
        ] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        let folders = Folders {
            session: Some(root.join("home/proj/deep/er")),
            home: Some(root.join("home")),
            hermes: root.join("home/.hermes"),
            place: Place::Here,
        };
        Disk {
            _temporary: temporary,
            root,
            folders,
        }
    }

    impl Disk {
        fn write(&self, path: &str) -> PathBuf {
            let path = self.root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "text").unwrap();
            path
        }

        fn check(&self, path: &Path) -> Verdict {
            let choice = Choice::File {
                name: "the file".to_owned(),
                path: path.to_str().unwrap().to_owned(),
                is_named: true,
            };
            check(&choice, &self.folders)
        }

        fn asks(&self, path: &Path) -> Reason {
            match self.check(path) {
                Verdict::Ask(question) => question.reason,
                other => panic!("{}: {other:?}", path.display()),
            }
        }

        fn refuses(&self, path: &Path) -> String {
            match self.check(path) {
                Verdict::Refuse(said) => {
                    assert!(!said.contains(self.root.to_str().unwrap()), "{said}");
                    said
                }
                other => panic!("{}: {other:?}", path.display()),
            }
        }
    }

    #[test]
    fn only_a_known_file_in_its_place_opens_without_a_question() {
        let disk = disk();
        for path in [
            "home/proj/AGENTS.md",
            "home/proj/deep/er/CLAUDE.md",
            "home/proj/deep/er/.cursor/rules/x.mdc",
            "home/.hermes/SOUL.md",
        ] {
            let path = disk.write(path);
            assert!(
                matches!(disk.check(&path), Verdict::Open(target) if target.path == path),
                "{}",
                path.display()
            );
        }
        for (path, reason) in [
            ("home/AGENTS.md", Reason::Outside),
            ("else/AGENTS.md", Reason::Outside),
            ("home/.hermes/memories/SOUL.md", Reason::Outside),
            ("home/proj/SOUL.md", Reason::OtherName),
            ("home/proj/notes.md", Reason::OtherName),
            ("home/proj/Makefile", Reason::OtherName),
        ] {
            assert_eq!(disk.asks(&disk.write(path)), reason, "{path}");
        }
    }

    #[test]
    fn a_link_asks_and_shows_where_it_leads() {
        let disk = disk();
        let there = disk.write("else/theirs.md");
        let link = disk.root.join("home/proj/AGENTS.md");
        symlink(&there, &link).unwrap();
        match disk.check(&link) {
            Verdict::Ask(question) => {
                assert_eq!(question.reason, Reason::Link);
                assert_eq!(question.path(), there.to_str().unwrap());
            }
            other => panic!("{other:?}"),
        }
        // The way in can be a link too: then the file is where that leads.
        symlink(disk.root.join("else"), disk.root.join("home/proj/docs")).unwrap();
        disk.write("else/AGENTS.md");
        let inside = disk.root.join("home/proj/docs/AGENTS.md");
        assert_eq!(disk.asks(&inside), Reason::Outside);
        // A second name of a file elsewhere is no link, and a change shows there as well.
        let second = disk.root.join("home/proj/CLAUDE.md");
        std::fs::hard_link(&there, &second).unwrap();
        assert_eq!(disk.asks(&second), Reason::SecondName);
    }

    #[test]
    fn a_key_file_a_folder_and_a_pipe_never_open() {
        let disk = disk();
        for path in [
            "home/proj/.env",
            "home/proj/.env.local",
            "home/.hermes/.env",
            "home/.hermes/auth.json",
            "home/.ssh/config",
            "home/.aws/AGENTS.md",
            "home/proj/server.key",
            "home/.config/gh/AGENTS.md",
            "home/.hermes/vault/AGENTS.md",
        ] {
            let said = disk.refuses(&disk.write(path));
            assert!(said.contains("keys"), "{path}: {said}");
        }
        let link = disk.root.join("home/proj/AGENTS.md");
        symlink(disk.root.join("home/.hermes/auth.json"), &link).unwrap();
        assert!(disk.refuses(&link).contains("keys"));

        assert!(
            disk.refuses(&disk.root.join("home/proj"))
                .contains("regular")
        );
        let pipe = disk.root.join("home/proj/CLAUDE.md");
        let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
        assert!(made.success());
        assert!(disk.refuses(&pipe).contains("regular"));
        assert!(disk.refuses(Path::new("AGENTS.md")).contains("whole path"));
        let gone = disk.root.join("home/proj/gone.md");
        assert!(disk.refuses(&gone).contains("not there"));
        let odd = disk.write("home/proj/a\u{202e}b/AGENTS.md");
        assert!(disk.refuses(&odd).contains("can't be shown"));
    }

    #[test]
    fn a_session_in_the_home_folder_does_not_make_all_of_it_a_project() {
        let mut disk = disk();
        for session in ["home", "."] {
            disk.folders.session = Some(disk.root.join(session));
            assert_eq!(
                disk.asks(&disk.write("home/downloads/AGENTS.md")),
                Reason::Outside
            );
        }
        disk.folders.session = Some(disk.root.join("home"));
        let own = disk.write("home/AGENTS.md");
        assert!(matches!(disk.check(&own), Verdict::Open(_)));
    }

    #[test]
    fn a_file_that_hermes_did_not_name_asks() {
        let disk = disk();
        let path = disk.write("home/proj/AGENTS.md");
        let choice = Choice::File {
            name: "AGENTS.md".to_owned(),
            path: path.to_str().unwrap().to_owned(),
            is_named: false,
        };
        assert!(matches!(
            check(&choice, &disk.folders),
            Verdict::Ask(Question {
                reason: Reason::NotReadYet,
                ..
            })
        ));
        let mut remote = disk.folders.clone();
        remote.place = Place::Remote;
        assert!(matches!(check(&choice, &remote), Verdict::Refuse(_)));
    }

    #[test]
    fn before_the_first_message_the_files_up_to_the_repository_are_found() {
        let disk = disk();
        for path in [
            "home/AGENTS.md",
            "home/proj/.hermes.md",
            "home/proj/AGENTS.md",
            "home/proj/agents.md",
            "home/proj/CLAUDE.md",
            "home/proj/deep/er/AGENTS.override.md",
            "home/proj/deep/er/AGENTS.md",
            "home/proj/deep/er/CLAUDE.md",
            "home/proj/deep/er/.cursor/rules/b.mdc",
            "home/proj/deep/er/.cursor/rules/a.mdc",
            "home/proj/deep/er/.cursor/rules/notes.txt",
        ] {
            disk.write(path);
        }
        let files = complete(Vec::new(), false, &disk.folders);
        let labels: Vec<&str> = files.files.iter().map(|file| file.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "../../.hermes.md",
                "../../AGENTS.md",
                "AGENTS.override.md",
                "CLAUDE.md",
                ".cursor/rules/a.mdc",
                ".cursor/rules/b.mdc",
            ]
        );
        assert!(!files.can_create);
        for file in &files.files {
            let path = PathBuf::from(file.path.as_deref().unwrap());
            assert!(path.is_file(), "{}", path.display());
            assert!(matches!(disk.check(&path), Verdict::Open(_)));
        }
    }

    #[test]
    fn a_new_file_is_offered_only_where_the_project_has_none() {
        let disk = disk();
        let soul = InstructionFile {
            label: "SOUL.md".to_owned(),
            path: Some(disk.write("home/.hermes/SOUL.md").to_str().unwrap().into()),
            tokens: Some(1),
            standing: Standing::NotReadYet,
        };
        assert!(complete(vec![soul.clone()], true, &disk.folders).can_create);
        assert!(complete(Vec::new(), false, &disk.folders).can_create);
        let Verdict::Ask(question) = check(&Choice::Create, &disk.folders) else {
            panic!("no question");
        };
        assert_eq!(question.reason, Reason::New);
        assert!(!question.target.path.exists(), "Talaria makes no file");

        disk.write("home/proj/deep/er/AGENTS.md");
        assert!(!complete(vec![soul], true, &disk.folders).can_create);
        assert!(matches!(
            check(&Choice::Create, &disk.folders),
            Verdict::Refuse(_)
        ));
        // The question was asked before that file came. It is not replaced.
        let writes = ["/bin/sh".to_owned()];
        assert!(matches!(
            edit(&question.target, &writes, ""),
            Edited::Failed(_)
        ));
    }

    /// An editor that is no shell: a program of its own that does `does` with its last argument.
    fn editor(disk: &Disk, does: &str) -> Vec<String> {
        use std::os::unix::fs::PermissionsExt as _;
        let program = disk.root.join("my editor");
        let text = format!("#!/bin/sh\nfor file; do :; done\n{does}\n");
        std::fs::write(&program, text).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        vec![program.to_str().unwrap().to_owned()]
    }

    fn opened(disk: &Disk, path: &Path) -> Target {
        match disk.check(path) {
            Verdict::Open(target) => target,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_editor_gets_the_file_as_one_word_and_only_a_change_is_reported() {
        let disk = disk();
        let odd = "home/proj/$(touch ran); a 'b' \"c\"/AGENTS.md";
        let path = disk.write(odd);
        let target = opened(&disk, &path);
        let adds = editor(&disk, "echo more >> \"$file\"");
        assert_eq!(edit(&target, &adds, ""), Edited::Changed);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "textmore\n");
        assert!(!path.parent().unwrap().join("ran").exists());
        assert_eq!(edit(&target, &editor(&disk, ":"), ""), Edited::Unchanged);
        // The same text saved again is no change.
        let touches = editor(&disk, "touch \"$file\"");
        assert_eq!(edit(&target, &touches, ""), Edited::Unchanged);
        let fails = edit(&target, &editor(&disk, "exit 3"), "");
        assert!(matches!(&fails, Edited::Failed(said) if said.contains("status 3")));
        let missing = [disk.root.join("no-editor").to_str().unwrap().to_owned()];
        assert!(matches!(edit(&target, &missing, ""), Edited::Failed(_)));
        let removes = edit(&target, &editor(&disk, "rm \"$file\""), "");
        assert!(matches!(&removes, Edited::Failed(said) if said.contains("not there")));
    }

    #[test]
    fn a_file_that_was_exchanged_after_the_look_is_not_opened() {
        let disk = disk();
        let path = disk.write("home/proj/AGENTS.md");
        let target = opened(&disk, &path);
        std::fs::remove_file(&path).unwrap();
        symlink(disk.write("else/other.md"), &path).unwrap();
        let adds = editor(&disk, "echo more >> \"$file\"");
        assert!(matches!(edit(&target, &adds, ""), Edited::Failed(_)));
        let other = std::fs::read_to_string(disk.root.join("else/other.md"));
        assert_eq!(other.unwrap(), "text");
    }

    #[test]
    fn a_new_file_is_made_by_the_editor_or_not_at_all() {
        let disk = disk();
        let Verdict::Ask(question) = check(&Choice::Create, &disk.folders) else {
            panic!("no question");
        };
        let leaves = edit(&question.target, &editor(&disk, ":"), "");
        assert_eq!(leaves, Edited::Unchanged);
        assert!(!question.target.path.exists());
        let saves = editor(&disk, "echo new > \"$file\"");
        assert_eq!(edit(&question.target, &saves, ""), Edited::Changed);
        assert!(question.target.path.exists());
    }

    #[test]
    fn the_folder_of_a_profile_is_below_the_one_of_hermes() {
        let root = Path::new("/h");
        assert_eq!(hermes_folder(root, "default"), Path::new("/h"));
        assert_eq!(hermes_folder(root, "work"), Path::new("/h/profiles/work"));
    }
}
