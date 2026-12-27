//! Saving an agent worktree's uncommitted work to a branch without disturbing the worktree.
//!
//! The folder's own branch, index and files are left exactly as they are: the snapshot is
//! built in a temporary index file, written as a tree, committed with the folder's HEAD as its
//! parent and published under a new branch name. Nothing is stashed, staged or checked out.

use super::{
    manage::{classify_ignored, os_path},
    *,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::ErrorKind,
    sync::atomic::{AtomicU64, Ordering},
};

/// Added to a worktree's own branch name to name the branch its saved work goes to; a second
/// save of different work gets `-saved-2`, and so on.
pub const SAVED_SUFFIX: &str = "-saved";

/// Who a saved commit names when the repository has no identity configured.
const NEUTRAL_NAME: &str = "Talaria workflow";
const NEUTRAL_EMAIL: &str = "talaria-workflow@localhost.invalid";

/// The folder every command runs in, and environment every command gets (empty outside tests).
struct Folder<'a> {
    path: &'a Path,
    env: &'a [(&'a str, &'a OsStr)],
}

impl Folder<'_> {
    /// Run git here with `input` on its standard input. It fetches nothing.
    fn run(&self, args: &[&OsStr], env: &[(&str, &OsStr)], input: &[u8]) -> Result<Output, String> {
        let mut all = self.env.to_vec();
        all.extend(NO_FETCH.map(|(name, value)| (name, OsStr::new(value))));
        all.extend_from_slice(env);
        run_on(self.path, args, &all, input)
    }

    /// The entries a command prints with a NUL behind each.
    fn entries(&self, args: &[&str], env: &[(&str, &OsStr)]) -> Result<Vec<Vec<u8>>, String> {
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        let listed = success(self.run(&args, env, &[])?)?;
        let entries = listed.split(|&b| b == 0).filter(|entry| !entry.is_empty());
        Ok(entries.map(<[u8]>::to_vec).collect())
    }
}

fn git_text(folder: &Folder, args: &[&OsStr], env: &[(&str, &OsStr)]) -> Result<String, String> {
    let printed = success(folder.run(args, env, &[])?)?;
    Ok(String::from_utf8_lossy(&printed).trim().to_string())
}

/// Whether git would take an author and a committer from the configuration or environment,
/// without guessing one from the host name.
fn identity_configured(folder: &Folder) -> bool {
    ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"]
        .iter()
        .all(|var| {
            git_text(
                folder,
                &[
                    "-c".as_ref(),
                    "user.useConfigOnly=true".as_ref(),
                    "var".as_ref(),
                    var.as_ref(),
                ],
                &[],
            )
            .is_ok()
        })
}

/// Who a commit made in `folder` names when the repository has no identity configured, as variables
/// for that command. Empty when it has one.
pub(super) fn identity(folder: &Path) -> &'static [(&'static str, &'static str)] {
    identity_for(&Folder {
        path: folder,
        env: &[],
    })
}

fn identity_for(folder: &Folder) -> &'static [(&'static str, &'static str)] {
    if identity_configured(folder) {
        &[]
    } else {
        &[
            ("GIT_AUTHOR_NAME", NEUTRAL_NAME),
            ("GIT_AUTHOR_EMAIL", NEUTRAL_EMAIL),
            ("GIT_COMMITTER_NAME", NEUTRAL_NAME),
            ("GIT_COMMITTER_EMAIL", NEUTRAL_EMAIL),
        ]
    }
}

/// What one save did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedWork {
    /// The branch that holds the snapshot, or `None` when nothing git could add differs from
    /// the folder's HEAD, new build output aside.
    pub branch: Option<String>,
    /// What the folder holds and the snapshot does not, apart from ignored files nobody staged and
    /// new build output: for example a file git may not open, a repository inside the folder, or a
    /// file outside a sparse checkout. It is still in the folder.
    pub skipped: Vec<String>,
    /// What could not be told about the snapshot, each a clause that ends in git's words.
    pub doubts: Vec<String>,
}

/// How many paths of a kind a saved commit's message names; the rest are counted.
const SKIPPED_IN_MESSAGE: usize = 50;
/// How many skipped paths a journal note names; the rest are counted.
const SKIPPED_IN_NOTE: usize = 5;
/// How many lines of what git said a doubt repeats; the rest are counted.
const LINES_IN_DOUBT: usize = 8;

/// Lists every new file, and a repository inside the folder as one path with a slash at the end.
const NEW_FILES: [&str; 4] = ["ls-files", "-z", "--others", "--exclude-standard"];
/// Lists the index: `<mode> <id> <stage>`, a tab and the path, in the order of the paths.
const INDEX: [&str; 3] = ["ls-files", "-z", "--stage"];

impl SavedWork {
    /// A plain clause saying what the snapshot lacks or may lack, or `None` when it lacks nothing.
    pub fn skipped_note(&self) -> Option<String> {
        let n = self.skipped.len();
        let skipped = (n > 0).then(|| {
            format!(
                "git could not add {n} path{}, which {} not saved and {} still in the worktree: {}",
                if n == 1 { "" } else { "s" },
                if n == 1 { "is" } else { "are" },
                if n == 1 { "is" } else { "are" },
                listed(&self.skipped, SKIPPED_IN_NOTE, ", ")
            )
        });
        let clauses: Vec<String> = skipped
            .into_iter()
            .chain(self.doubts.iter().cloned())
            .collect();
        (!clauses.is_empty()).then(|| clauses.join("; "))
    }

    /// Note paths the snapshot does not hold, each once.
    fn skip(&mut self, paths: Vec<String>) {
        let mut known: BTreeSet<String> = self.skipped.iter().cloned().collect();
        let new = paths.into_iter().filter(|path| known.insert(path.clone()));
        self.skipped.extend(new);
    }
}

/// The first `shown` of `paths`, control characters escaped, then a count of the rest.
pub(super) fn listed(paths: &[String], shown: usize, separator: &str) -> String {
    let mut text = paths
        .iter()
        .take(shown)
        .map(|path| {
            path.chars()
                .flat_map(|c| {
                    if c.is_control() {
                        c.escape_default().collect::<Vec<_>>()
                    } else {
                        vec![c]
                    }
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join(separator);
    if paths.len() > shown {
        text.push_str(&format!("{separator}and {} more", paths.len() - shown));
    }
    text
}

/// One message `git add --ignore-errors` writes about a path it left out: the text before the
/// path's opening quote, the text that follows its closing quote, and whether that text ends
/// the line.
struct Skipped {
    opening: &'static str,
    after_quote: &'static str,
    ends_line: bool,
}
/// The untranslated messages. A nested repository with no commit gets the first on every Git;
/// Git 2.53 and later adds the second for the same folder.
const SKIPPED: [Skipped; 3] = [
    Skipped {
        opening: "error: '",
        after_quote: " does not have a commit checked out",
        ends_line: true,
    },
    Skipped {
        opening: "error: unable to index file '",
        after_quote: "",
        ends_line: true,
    },
    // The directory warning goes on after the quote (": Permission denied").
    Skipped {
        opening: "warning: could not open directory '",
        after_quote: ": ",
        ends_line: false,
    },
];
/// How every message git writes here starts.
const MESSAGE_STARTS: [&str; 3] = ["error: ", "warning: ", "fatal: "];

/// The paths `git add --ignore-errors` reports it could not read, each once, in the order git
/// first named them, from its untranslated error output. Git prints a name as it is, with no
/// escaping, and a name can hold a quote or a newline, so a path ends at a quote that closes
/// its message and is followed by the next message or the end. A line inside a name is part
/// of the name even when it starts as git's messages do (`warning: draft`). Only a name that
/// holds a line opening one of the messages in [`SKIPPED`] cannot be told from two messages,
/// and is not recognised.
fn unreadable_paths(stderr: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = stderr;
    while let Some((at, form)) = SKIPPED
        .iter()
        .filter_map(|form| rest.find(form.opening).map(|at| (at, form)))
        .min_by_key(|(at, _)| *at)
    {
        let after = &rest[at + form.opening.len()..];
        let mut end = None;
        let mut from = 0;
        while let Some(quote) = after[from..].find('\'') {
            let quote = from + quote;
            from = quote + 1;
            let Some(tail) = after[quote + 1..].strip_prefix(form.after_quote) else {
                continue;
            };
            let line_end = tail.find('\n').unwrap_or(tail.len());
            let next = tail.get(line_end + 1..).unwrap_or("");
            if (!form.ends_line || line_end == 0)
                && (next.is_empty() || MESSAGE_STARTS.iter().any(|p| next.starts_with(p)))
            {
                end = Some(quote);
                break;
            }
        }
        // A quote that closes a later message about a skipped path is not this one's: that
        // message opens on a line between. Any other line between is part of the name.
        let end = end.filter(|end| {
            !after[..*end]
                .split('\n')
                .skip(1)
                .any(|line| SKIPPED.iter().any(|form| line.starts_with(form.opening)))
        });
        let Some(end) = end else {
            // Some other message that opens the same way; the ones after it are still read.
            rest = after;
            continue;
        };
        let path = after[..end].trim_end_matches('/');
        if !path.is_empty() && !found.iter().any(|p| p == path) {
            found.push(path.to_owned());
        }
        rest = &after[end..];
    }
    found
}

/// The new build output in `folder`, which a save leaves out: folders, at any depth, in which
/// neither the folder's index nor its HEAD has a file. Paths are as git prints them, in order, and
/// none is inside another.
fn build_output(folder: &Folder) -> Result<Vec<Vec<u8>>, String> {
    // Named once, with a slash at the end, and not file by file.
    let whole = [&NEW_FILES[..], &["--directory", "--with-tree=HEAD"]].concat();
    let mut folders = folder.entries(&whole, &[])?;
    folders.retain(|path| path.ends_with(b"/"));
    if folders.is_empty() {
        return Ok(folders);
    }
    let mut judged: BTreeMap<Vec<u8>, bool> = BTreeMap::new();
    for file in folder.entries(&NEW_FILES, &[])? {
        let Some(new) = folders.iter().find(|new| file.starts_with(new)) else {
            continue;
        };
        for end in (new.len()..=file.len()).filter(|&end| file[end - 1] == b'/') {
            let inside = &file[..end];
            let left_out = *judged
                .entry(inside.to_vec())
                .or_insert_with(|| classify_ignored(folder.path, inside).holds_no_work());
            if left_out {
                break;
            }
        }
    }
    judged.retain(|_, left_out| *left_out);
    Ok(judged.into_keys().collect())
}

/// The paths among the entries of [`INDEX`] that are a commit in another repository.
fn submodules(index: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let paths = index.iter().filter_map(|entry| submodule_path(entry));
    paths.map(<[u8]>::to_vec).collect()
}

/// Whether nothing is at `path` any more. A path that may not be looked at is not gone.
fn gone(path: &Path) -> bool {
    path.symlink_metadata()
        .is_err_and(|e| matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory))
}

/// Whether anything is in the place of a submodule. A new worktree has an empty folder there.
fn filled(place: &Path) -> bool {
    fs::read_dir(place).map_or_else(|_| !gone(place), |mut entries| entries.next().is_some())
}

/// Whether the submodule at `path` holds something that the commit checked out in it does not. The
/// folder's own git never says so.
fn holds_more(folder: &Folder, path: &[u8]) -> bool {
    let place = folder.path.join(os_path(path));
    let inside = Folder {
        path: &place,
        env: folder.env,
    };
    filled(&place) && !settled(&inside)
}

/// The submodules of `folder` that hold anything at all.
pub(super) fn filled_submodules(folder: &Path) -> Result<Vec<String>, String> {
    let index = Folder {
        path: folder,
        env: &[],
    }
    .entries(&INDEX, &[])?;
    let mut paths = submodules(&index);
    paths.retain(|path| filled(&folder.join(os_path(path))));
    let shown = paths.iter().map(|path| String::from_utf8_lossy(path));
    Ok(shown.map(|path| format!("{path}/")).collect())
}

/// Whether a repository inside the folder is one git can read, with no change in it. Git runs in
/// it with the same precautions as in the worktree, which an agent can configure as well.
fn settled(repo: &Folder) -> bool {
    let top = ["rev-parse", "--show-toplevel"].map(OsStr::new);
    let top = repo.run(&top, &[], &[]).and_then(success);
    top.and_then(|top| path_output(&top))
        .is_ok_and(|top| canonical(repo.path) == Ok(top))
        && repo.entries(&STATUS, &[]).is_ok_and(|left| left.is_empty())
        && !any_holds_more(repo)
}

fn any_holds_more(folder: &Folder) -> bool {
    folder.entries(&INDEX, &[]).map_or(true, |index| {
        submodules(&index)
            .iter()
            .any(|path| holds_more(folder, path))
    })
}

/// Whether a submodule in `folder` holds something that no commit there does, or git cannot tell.
/// [`STATUS`] says nothing of it.
pub(crate) fn submodules_hold_more(folder: &Path) -> bool {
    any_holds_more(&Folder {
        path: folder,
        env: &[],
    })
}

/// Whether the folder at `path` is a repository of its own. Git would run in it to see whether it
/// changed, and read configuration there that an agent wrote.
fn is_repository(path: &Path) -> bool {
    present(&path.join(".git"))
}

/// Whether `path`, as git printed it, is still a place of the folder itself, and not one behind a
/// link or inside another repository.
fn in_folder(folder: &Path, path: &[u8]) -> bool {
    let path = folder.join(os_path(path));
    present(&path)
        && !path
            .ancestors()
            .skip(1)
            .take_while(|above| *above != folder)
            .any(|above| above.is_symlink() || is_repository(above))
}

/// The new files and repositories the agent staged, or has a conflict in. `git add --all` passes
/// over those that git ignores.
fn staged(folder: &Folder) -> Result<Vec<Vec<u8>>, String> {
    folder.entries(
        &[
            "diff-index",
            "-z",
            "--cached",
            "--name-only",
            "--no-renames",
            "--diff-filter=AU",
            "HEAD",
        ],
        &[],
    )
}

/// What the folder holds and the snapshot in the temporary index does not. This is looked up after
/// everything was added, so it does not matter why git left a path out. Only ignored files that
/// are not among the `staged` ones and the folders in `build_output` are not named.
fn not_held(
    folder: &Folder,
    env: &[(&str, &OsStr)],
    build_output: &[Vec<u8>],
    staged: &[Vec<u8>],
) -> Result<Vec<String>, String> {
    let shown =
        |path: &[u8]| String::from_utf8_lossy(path.strip_suffix(b"/").unwrap_or(path)).into_owned();
    let mut missing = Vec::new();
    for path in folder.entries(&NEW_FILES, env)? {
        // They are in order and not inside each other, so only the last one before it can hold it.
        let before = build_output.partition_point(|left_out| *left_out <= path);
        let left_out = before.checked_sub(1).map(|at| &build_output[at]);
        if !left_out.is_some_and(|left_out| path.starts_with(left_out)) {
            missing.push(shown(&path));
        }
    }
    let changes = folder.entries(
        &[
            "status",
            "--porcelain=2",
            "-z",
            "--no-renames",
            "--untracked-files=no",
            "--ignore-submodules=dirty",
        ],
        env,
    )?;
    let mut moved = Vec::new();
    for change in &changes {
        // `1 <XY> <submodule> <mode in HEAD> <mode in the index> <mode on disk> <id> <id> <path>`,
        // where X is what the index changes and Y what the disk changes after that.
        let fields: Vec<&[u8]> = change.splitn(9, |&b| b == b' ').collect();
        let [b"1", &[in_index, on_disk], _, _, mode, _, _, _, path] = fields[..] else {
            continue;
        };
        let differs = !matches!(on_disk, b'.' | b'D');
        if mode == b"160000" {
            // The snapshot has the id of its commit, and the commit itself is only there.
            if differs || in_index != b'.' {
                moved.push(path);
            }
        } else if differs {
            missing.push(shown(path));
        }
    }
    let index = folder.entries(&INDEX, env)?;
    let held: Vec<&[u8]> = index
        .iter()
        .filter_map(|entry| entry.splitn(2, |&b| b == b'\t').nth(1))
        .collect();
    let first_from = |path: &[u8]| held.get(held.partition_point(|held| *held < path)).copied();
    for path in staged {
        let below = [path, &b"/"[..]].concat();
        let held = first_from(path) == Some(path)
            || first_from(&below).is_some_and(|next| next.starts_with(&below));
        if !held && !gone(&folder.path.join(os_path(path))) {
            missing.push(shown(path));
        }
    }
    for path in submodules(&index) {
        if moved.contains(&&path[..]) || holds_more(folder, &path) {
            missing.push(format!(
                "{} (a submodule or another repository)",
                shown(&path)
            ));
        }
    }
    Ok(missing)
}

/// Fill the temporary index with what is on disk and write it as a tree, noting in `work` what it
/// lacks.
fn snapshot(
    folder: &Folder,
    index: &Path,
    head: &str,
    build_output: &[Vec<u8>],
    work: &mut SavedWork,
) -> Result<String, String> {
    // Every command on the temporary index goes through the shared repository hardening:
    // writing an index can re-read a racily clean file through its filter.
    let env = [
        ("GIT_INDEX_FILE", index.as_os_str()),
        ("LC_ALL", OsStr::new("C")),
    ];
    git_text(folder, &["read-tree".as_ref(), head.as_ref()], &env)?;
    let mut repositories = submodules(&folder.entries(&INDEX, &env)?);
    // Where the agent took a submodule out of its index, the files are ones of this repository. `git
    // add` passes over them as long as the index of the snapshot has the submodule.
    if let Ok(index) = folder.entries(&INDEX, &[]) {
        let kept = submodules(&index);
        let (kept, removed): (Vec<_>, Vec<_>) = repositories
            .into_iter()
            .partition(|path| kept.contains(path));
        if !removed.is_empty() {
            let args = ["update-index", "-z", "--force-remove", "--stdin"].map(OsStr::new);
            success(folder.run(&args, &env, &removed.join(&0))?)?;
        }
        repositories = kept;
    }
    // Any other is no repository, which `git add` can tell without running git in it.
    repositories.retain(|path| {
        in_folder(folder.path, path) && is_repository(&folder.path.join(os_path(path)))
    });

    // Pathspecs go in on standard input: there can be too many for a command line. With
    // --ignore-errors git indexes everything it can read and exits 1 when it could not read
    // something; the snapshot still holds the rest.
    let add = |how: &str, pathspecs: Vec<Vec<u8>>| {
        let args = [
            "add",
            how,
            "--ignore-errors",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ];
        let added = folder.run(&args.map(OsStr::new), &env, &pathspecs.join(&0))?;
        match added.status.code() {
            Some(0 | 1) => Ok(added),
            _ => Err(failure(&added)),
        }
    };
    let literal = |magic: &str, path: &[u8]| [magic.as_bytes(), path].concat();
    let left_out = build_output.iter().chain(&repositories).map(|path| {
        literal(
            ":(exclude,literal)",
            path.strip_suffix(b"/").unwrap_or(path),
        )
    });
    let mut added = vec![add(
        "--all",
        [b":/".to_vec()].into_iter().chain(left_out).collect(),
    )?];
    if !repositories.is_empty() {
        let args = ["update-index", "-z", "--stdin"].map(OsStr::new);
        let updated = folder.run(&args, &env, &repositories.join(&0))?;
        if !updated.status.success() {
            work.doubts.push(format!(
                "new commits in its submodules may not be saved: {}",
                failure(&updated)
            ));
        }
    }
    let staged = staged(folder).unwrap_or_else(|error| {
        work.doubts.push(format!(
            "staged files that git ignores may not be saved: {error}"
        ));
        Vec::new()
    });
    let files: Vec<Vec<u8>> = staged
        .iter()
        .filter(|path| {
            let place = folder.path.join(os_path(path));
            in_folder(folder.path, path)
                && place.symlink_metadata().is_ok_and(|meta| !meta.is_dir())
        })
        .map(|path| literal(":(literal)", path))
        .collect();
    let mut complaints = Vec::new();
    if !files.is_empty() {
        // The rest is saved all the same.
        match add("--force", files) {
            Ok(forced) => added.push(forced),
            Err(error) => complaints.push(error),
        }
    }
    for added in added {
        let said = String::from_utf8_lossy(&added.stderr);
        work.skip(unreadable_paths(&said));
        if !added.status.success() {
            let lines = said.lines().filter(|line| !line.starts_with("hint:"));
            complaints.extend(lines.map(str::to_owned));
        }
    }
    match not_held(folder, &env, build_output, &staged) {
        Ok(paths) => {
            work.skip(paths);
            if !work.skipped.is_empty() {
                // What git complained of is among them. Why it gave up on all of them is not.
                complaints.retain(|line| line.starts_with("fatal:"));
            }
        }
        Err(error) => complaints.push(error),
    }
    if !complaints.is_empty() {
        let complaints = listed(&complaints, LINES_IN_DOUBT, " ");
        work.doubts
            .push(format!("the save may be incomplete: {complaints}"));
    }
    // A partial clone can lack the object of a file that is not on disk.
    let write = ["write-tree", "--missing-ok"].map(OsStr::new);
    git_text(folder, &write, &env)
}

/// Save `folder`'s uncommitted changes, tracked and untracked (ignored files nobody staged and
/// new build output stay out), as a commit on a new branch named `branch` (or `branch-2`,
/// `branch-3` and so on when that name is taken by other work). The branch is `None` when there
/// is nothing to save. When a branch of that series already holds exactly this work on this HEAD,
/// its name is returned and nothing new is made. A path git cannot add is left out, named in the
/// commit's message and in [`SavedWork::skipped`], and everything else is still saved; only a
/// snapshot that cannot be written at all fails the save. The folder has to be the agent's own
/// worktree, which [`GitWorktrees::agent_folder`] tells.
pub fn save_uncommitted(folder: &Path, branch: &str, message: &str) -> Result<SavedWork, String> {
    save_in(
        &Folder {
            path: folder,
            env: &[],
        },
        branch,
        message,
    )
}

fn save_in(folder: &Folder, branch: &str, message: &str) -> Result<SavedWork, String> {
    let head = git_text(
        folder,
        &[
            "rev-parse".as_ref(),
            "--verify".as_ref(),
            "HEAD^{commit}".as_ref(),
        ],
        &[],
    )
    .map_err(|e| format!("cannot read the worktree's HEAD: {e}"))?;
    let head_tree = git_text(
        folder,
        &["rev-parse".as_ref(), format!("{head}^{{tree}}").as_ref()],
        &[],
    )?;
    // Two saves can run at once, also of one folder.
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    let index_name = format!(
        "talaria-save-{}-{}.index",
        std::process::id(),
        NUMBER.fetch_add(1, Ordering::Relaxed)
    );
    let index = PathBuf::from(git_text(
        folder,
        &[
            "rev-parse".as_ref(),
            "--path-format=absolute".as_ref(),
            "--git-path".as_ref(),
            index_name.as_ref(),
        ],
        &[],
    )?);
    let mut work = SavedWork::default();
    let build_output = build_output(folder).unwrap_or_else(|error| {
        work.doubts
            .push(format!("new build output may be saved too: {error}"));
        Vec::new()
    });
    let tree = snapshot(folder, &index, &head, &build_output, &mut work);
    let _ = fs::remove_file(&index);
    let _ = fs::remove_file(index.with_extension("index.lock"));
    let tree = tree.map_err(|e| format!("cannot build a snapshot of the folder: {e}"))?;
    if tree == head_tree {
        return Ok(work);
    }
    let build_output: Vec<String> = build_output
        .iter()
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .collect();
    let mut message = message.to_owned();
    for (why, paths) in [
        ("Git could not add these paths", &work.skipped),
        ("These folders look like build output", &build_output),
    ] {
        if !paths.is_empty() {
            message.push_str(&format!(
                "\n\n{why}, so this commit does not hold them; they are still in the worktree:\n{}",
                listed(paths, SKIPPED_IN_MESSAGE, "\n")
            ));
        }
    }
    if !work.doubts.is_empty() {
        message.push_str(&format!(
            "\n\nNot certain about this commit: {}",
            work.doubts.join("; ")
        ));
    }
    message.push('\n');
    let saved = |name: String| SavedWork {
        branch: Some(name),
        ..work.clone()
    };
    let identity: Vec<(&str, &OsStr)> = identity_for(folder)
        .iter()
        .map(|(name, value)| (*name, OsStr::new(*value)))
        .collect();
    let mut commit: Option<String> = None;
    for number in 1_u64.. {
        let name = if number == 1 {
            branch.to_string()
        } else {
            format!("{branch}-{number}")
        };
        let reference = format!("refs/heads/{name}");
        let finds = |what: &str| {
            let args = ["rev-parse", "--verify", "--quiet", what].map(OsStr::new);
            let found = git_text(folder, &args, &[]).ok();
            found.filter(|found| !found.is_empty())
        };
        let holds_it = |tip: &str| {
            let both = [format!("{tip}^{{tree}}"), format!("{tip}^")];
            let args = ["rev-parse", &both[0], &both[1]].map(OsStr::new);
            git_text(folder, &args, &[])
                .is_ok_and(|both| both.lines().eq([tree.as_str(), head.as_str()]))
        };
        if let Some(tip) = finds(&format!("{reference}^{{commit}}")) {
            if holds_it(&tip) {
                return Ok(saved(name));
            }
            continue;
        }
        let made = match &commit {
            Some(made) => made.clone(),
            None => {
                // The names in the message can be too long for a command line as well.
                let args = [
                    "commit-tree",
                    "--no-gpg-sign",
                    &tree,
                    "-p",
                    &head,
                    "-F",
                    "-",
                ];
                let made = folder
                    .run(&args.map(OsStr::new), &identity, message.as_bytes())
                    .and_then(success)
                    .map_err(|e| format!("cannot write the saved commit: {e}"))?;
                let made = String::from_utf8_lossy(&made).trim().to_owned();
                commit = Some(made.clone());
                made
            }
        };
        // An empty old value makes the update fail if the branch appeared in the meantime.
        match git_text(
            folder,
            &[
                "update-ref".as_ref(),
                "-m".as_ref(),
                "talaria: save uncommitted work".as_ref(),
                reference.as_ref(),
                made.as_ref(),
                "".as_ref(),
            ],
            &[],
        ) {
            Ok(_) => return Ok(saved(name)),
            Err(error) => match finds(&reference) {
                // Somebody else was faster, perhaps with the same work.
                Some(tip) if holds_it(&tip) => return Ok(saved(name)),
                Some(_) => {}
                None => return Err(format!("cannot create branch {name}: {error}")),
            },
        }
    }
    unreachable!("the branch numbers never run out")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let args: Vec<&OsStr> = args.iter().map(|a| OsStr::new(*a)).collect();
        text(dir, &args).unwrap_or_else(|e| panic!("git {args:?}: {e}"))
    }

    fn raw_git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    /// A repository with a local identity, one commit, an ignore rule and a linked worktree.
    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.name", "Fixture Person"]);
        git(&repo, &["config", "user.email", "fixture@example.invalid"]);
        fs::write(repo.join("base.txt"), "base\n").unwrap();
        fs::write(repo.join(".gitignore"), "secret.env\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "base"]);
        let tree = temp.path().join("tree");
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "agent",
                tree.to_str().unwrap(),
            ],
        );
        (temp, repo, tree)
    }

    /// A runner that was killed can still be saving when the next one saves the same folder.
    #[test]
    fn two_saves_at_once_of_the_same_work_make_one_branch() {
        for _ in 0..12 {
            let (_temp, repo, tree) = fixture();
            fs::write(tree.join("new.txt"), "new").unwrap();
            let start = std::sync::Barrier::new(4);
            let names: Vec<_> = std::thread::scope(|scope| {
                let save = || {
                    start.wait();
                    save_uncommitted(&tree, "agent-saved", "saved work").unwrap()
                };
                let saves: Vec<_> = (0..4).map(|_| scope.spawn(save)).collect();
                saves.into_iter().map(|one| one.join().unwrap()).collect()
            });
            for saved in names {
                assert_eq!(saved.branch.as_deref(), Some("agent-saved"));
            }
            let all = git(
                &repo,
                &[
                    "for-each-ref",
                    "--format=%(refname:short)",
                    "refs/heads/agent-*",
                ],
            );
            assert_eq!(all, "agent-saved");
        }
    }

    #[test]
    fn uncommitted_work_is_saved_without_touching_the_folder() {
        let (_temp, repo, tree) = fixture();
        fs::write(tree.join("base.txt"), "edited\n").unwrap();
        fs::write(tree.join("staged.txt"), "staged\n").unwrap();
        git(&tree, &["add", "staged.txt"]);
        fs::write(tree.join("new.txt"), "new\n").unwrap();
        fs::write(tree.join("secret.env"), "TOKEN=1\n").unwrap();
        let status_before = git(&tree, &["status", "--porcelain"]);
        let head_before = git(&tree, &["rev-parse", "HEAD"]);
        let saved = save_uncommitted(&tree, "agent-saved", "saved work")
            .unwrap()
            .branch
            .unwrap();
        assert_eq!(saved, "agent-saved");
        // The folder, its branch and its index are exactly as they were.
        assert_eq!(git(&tree, &["status", "--porcelain"]), status_before);
        assert_eq!(git(&tree, &["rev-parse", "HEAD"]), head_before);
        assert_eq!(git(&tree, &["branch", "--show-current"]), "agent");
        assert_eq!(git(&tree, &["stash", "list"]), "");
        // The saved commit holds every change except the ignored file, on top of HEAD.
        let files = git(&repo, &["ls-tree", "-r", "--name-only", "agent-saved"]);
        for name in ["base.txt", "staged.txt", "new.txt"] {
            assert!(files.lines().any(|f| f == name), "{files}");
        }
        assert!(!files.contains("secret.env"), "{files}");
        assert_eq!(git(&repo, &["show", "agent-saved:base.txt"]), "edited");
        assert_eq!(git(&repo, &["rev-parse", "agent-saved^"]), head_before);
        // The repository's own identity is used.
        assert_eq!(
            git(&repo, &["log", "-1", "--format=%an <%ae>", "agent-saved"]),
            "Fixture Person <fixture@example.invalid>"
        );
        // No temporary index is left behind.
        let gitdir = PathBuf::from(git(&tree, &["rev-parse", "--absolute-git-dir"]));
        assert!(!fs::read_dir(&gitdir).unwrap().any(|e| {
            e.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("talaria-save")
        }),);
    }

    #[test]
    fn a_clean_folder_saves_nothing_and_the_same_work_is_not_saved_twice() {
        let (_temp, repo, tree) = fixture();
        let branch = |tree: &Path| save_uncommitted(tree, "agent-saved", "m").unwrap().branch;
        assert_eq!(branch(&tree), None);
        fs::write(tree.join("secret.env"), "only ignored\n").unwrap();
        assert_eq!(branch(&tree), None);
        fs::write(tree.join("new.txt"), "one\n").unwrap();
        let first = branch(&tree);
        assert_eq!(first.as_deref(), Some("agent-saved"));
        assert_eq!(branch(&tree), first);
        // Different work later gets the next name; the first branch is untouched.
        let tip = git(&repo, &["rev-parse", "agent-saved"]);
        fs::write(tree.join("new.txt"), "two\n").unwrap();
        let second = branch(&tree);
        assert_eq!(second.as_deref(), Some("agent-saved-2"));
        assert_eq!(git(&repo, &["rev-parse", "agent-saved"]), tip);
    }

    /// The files the commit at `branch` holds beyond the fixture's own two.
    fn saved_files(repo: &Path, branch: &str) -> Vec<String> {
        git(repo, &["ls-tree", "-r", "--name-only", branch])
            .lines()
            .filter(|name| !["base.txt", ".gitignore"].contains(name))
            .map(str::to_owned)
            .collect()
    }
    fn write(tree: &Path, files: &[&str]) {
        for file in files {
            fs::create_dir_all(tree.join(file).parent().unwrap()).unwrap();
            fs::write(tree.join(file), "x\n").unwrap();
        }
    }

    #[test]
    fn new_build_output_is_not_saved_and_alone_makes_no_branch() {
        let (_temp, repo, tree) = fixture();
        // `gone/` is what a moved package leaves behind: a new folder with nothing else in it.
        write(&tree, &["__pycache__/a.pyc", "gone/sub/__pycache__/b.pyc"]);
        let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
        assert_eq!(saved, SavedWork::default());
        assert_eq!(git(&repo, &["branch", "--list", "agent-saved*"]), "");
        // Real files are saved without the output beside them. A listed name without its
        // evidence is a real folder, and so is a `dist` folder even beside a manifest.
        write(
            &tree,
            &[
                "gone/kept.py",
                "tools/__pycache__/by_hand.py",
                "package.json",
                "dist/page.html",
                "node_modules/dep/index.js",
            ],
        );
        let branch = save_uncommitted(&tree, "agent-saved", "m").unwrap().branch;
        assert_eq!(branch.as_deref(), Some("agent-saved"));
        assert_eq!(
            saved_files(&repo, "agent-saved"),
            [
                "dist/page.html",
                "gone/kept.py",
                "package.json",
                "tools/__pycache__/by_hand.py"
            ]
        );
        // The commit says what it leaves out.
        let message = git(&repo, &["log", "-1", "--format=%B", "agent-saved"]);
        assert!(
            message.ends_with("\n__pycache__/\ngone/sub/__pycache__/\nnode_modules/"),
            "{message}"
        );
        // More build output later is not other work.
        write(&tree, &["__pycache__/c.pyc", "tools/sub/__pycache__/d.pyc"]);
        let again = save_uncommitted(&tree, "agent-saved", "m").unwrap().branch;
        assert_eq!(again, branch);
    }

    #[test]
    fn build_output_git_ignores_is_not_named_and_hides_no_message() {
        let (_temp, repo, tree) = fixture();
        write(&tree, &["pkg/real.py", "pkg/__pycache__/a.pyc"]);
        fs::write(tree.join("pkg/.gitignore"), "__pycache__/\n").unwrap();
        // Git reports what it cannot save, and nothing else.
        git(&tree, &["init", "-q", "unborn"]);
        let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
        assert_eq!(saved.skipped, ["unborn"]);
        assert_eq!(
            saved_files(&repo, "agent-saved"),
            ["pkg/.gitignore", "pkg/real.py"]
        );
        let message = git(&repo, &["log", "-1", "--format=%B", "agent-saved"]);
        assert!(!message.contains("__pycache__"), "{message}");
    }

    #[test]
    fn a_file_git_knows_is_saved_whatever_its_folder_is_called() {
        let (_temp, repo, tree) = fixture();
        write(
            &tree,
            &["package.json", "node_modules/a.js", "node_modules/b.js"],
        );
        git(&tree, &["add", "."]);
        git(&tree, &["commit", "-q", "-m", "vendored"]);
        fs::write(tree.join("node_modules/a.js"), "edited\n").unwrap();
        // The folder is untracked now, and still in the commit the save builds on.
        git(&tree, &["rm", "-r", "-q", "--cached", "node_modules"]);
        // The agent staged this one.
        write(&tree, &["lib/__pycache__/staged.pyc"]);
        git(&tree, &["add", "lib"]);
        let branch = save_uncommitted(&tree, "agent-saved", "m").unwrap().branch;
        let branch = branch.expect("the edit is saved");
        assert_eq!(
            git(&repo, &["show", &format!("{branch}:node_modules/a.js")]),
            "edited"
        );
        assert!(saved_files(&repo, &branch).contains(&"lib/__pycache__/staged.pyc".to_owned()));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_and_an_odd_name_do_not_mislead_the_look_for_build_output() {
        use std::os::unix::ffi::OsStrExt;
        let (temp, repo, tree) = fixture();
        // Nothing outside the worktree is looked at through a link.
        let outside = temp.path().join("outside");
        write(&outside, &["__pycache__/a.pyc"]);
        std::os::unix::fs::symlink(&outside, tree.join("link")).unwrap();
        fs::create_dir(tree.join("new")).unwrap();
        std::os::unix::fs::symlink(outside.join("__pycache__"), tree.join("new/__pycache__"))
            .unwrap();
        // A name that reads like a pathspec, and one that is not UTF-8.
        write(
            &tree,
            &[
                ":(top)*/__pycache__/a.pyc",
                "[a]/__pycache__/b.pyc",
                "a/real.txt",
            ],
        );
        let (raw, shown) = if cfg!(target_os = "linux") {
            (&b"caf\xe9"[..], "\"caf\\351/real.txt\"")
        } else {
            // macOS refuses such a name.
            ("caf\u{e9}".as_bytes(), "\"caf\\303\\251/real.txt\"")
        };
        let raw = tree.join(OsStr::from_bytes(raw));
        write(&raw, &["__pycache__/c.pyc", "real.txt"]);
        let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
        assert_eq!(saved.branch.as_deref(), Some("agent-saved"));
        assert_eq!(
            saved_files(&repo, "agent-saved"),
            ["a/real.txt", shown, "link", "new/__pycache__"]
        );
    }

    #[test]
    fn a_neutral_identity_is_used_when_none_is_configured() {
        let (temp, repo, tree) = fixture();
        git(&repo, &["config", "--unset", "user.name"]);
        git(&repo, &["config", "--unset", "user.email"]);
        fs::write(tree.join("new.txt"), "x\n").unwrap();
        // Git reads no global or system configuration, so the machine's identity is not seen.
        let empty = temp.path().join("empty.gitconfig");
        fs::write(&empty, "").unwrap();
        let env = [
            ("GIT_CONFIG_GLOBAL", empty.as_os_str()),
            ("GIT_CONFIG_NOSYSTEM", OsStr::new("1")),
        ];
        let folder = Folder {
            path: &tree,
            env: &env,
        };
        assert!(!identity_configured(&folder));
        let saved = save_in(&folder, "agent-saved", "m")
            .unwrap()
            .branch
            .unwrap();
        assert_eq!(
            git(
                &repo,
                &["log", "-1", "--format=%an <%ae>|%cn <%ce>", &saved]
            ),
            format!("{NEUTRAL_NAME} <{NEUTRAL_EMAIL}>|{NEUTRAL_NAME} <{NEUTRAL_EMAIL}>")
        );
        // The repository's configuration was not changed to get there.
        assert!(
            text(
                &repo,
                &["config".as_ref(), "--local".as_ref(), "user.name".as_ref()]
            )
            .is_err()
        );
    }

    #[test]
    fn a_repository_hook_does_not_run_when_the_branch_is_made() {
        let (temp, repo, tree) = fixture();
        let marker = temp.path().join("hook-ran");
        let hooks = temp.path().join("hooks");
        fs::create_dir(&hooks).unwrap();
        let hook = hooks.join("reference-transaction");
        fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        }
        git(
            &repo,
            &["config", "core.hooksPath", hooks.to_str().unwrap()],
        );
        fs::write(tree.join("new.txt"), "x\n").unwrap();
        assert!(
            save_uncommitted(&tree, "agent-saved", "m")
                .unwrap()
                .branch
                .is_some()
        );
        assert!(!marker.exists(), "a repository hook ran");
    }

    #[test]
    fn a_path_git_cannot_read_is_left_out_and_everything_else_is_saved() {
        let (_temp, repo, tree) = fixture();
        fs::write(tree.join("work.txt"), "kept\n").unwrap();
        // A nested repository with no commit cannot be indexed, whoever runs the save.
        let nested = tree.join("nested");
        fs::create_dir(&nested).unwrap();
        git(&nested, &["init", "-q"]);
        // A file nobody may read, unless the tests run with every permission.
        let locked = tree.join("locked.txt");
        fs::write(&locked, "secret\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        }
        let unreadable = fs::read(&locked).is_err();
        let saved = save_uncommitted(&tree, "agent-saved", "saved work").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
        }
        let branch = saved.branch.clone().expect("the readable work is saved");
        assert_eq!(git(&repo, &["show", &format!("{branch}:work.txt")]), "kept");
        let files = git(&repo, &["ls-tree", "-r", "--name-only", &branch]);
        assert!(!files.contains("nested"), "{files}");
        let mut expected = vec!["nested".to_string()];
        if unreadable {
            assert!(!files.contains("locked.txt"), "{files}");
            expected.insert(0, "locked.txt".into());
        }
        assert_eq!(saved.skipped, expected);
        // The commit's message and the note both name what was left out.
        let body = git(&repo, &["log", "-1", "--format=%B", &branch]);
        assert!(
            body.starts_with("saved work\n\nGit could not add these paths"),
            "{body}"
        );
        assert!(body.lines().any(|l| l == "nested"), "{body}");
        let note = saved.skipped_note().unwrap();
        assert!(
            note.contains("not saved and are still in the worktree: ")
                || note.contains("not saved and is still in the worktree: nested"),
            "{note}"
        );
        // When nothing readable changed, no branch is made, but the skipped path is still named.
        let (_temp, _repo, tree) = fixture();
        let nested = tree.join("nested");
        fs::create_dir(&nested).unwrap();
        git(&nested, &["init", "-q"]);
        let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
        assert_eq!(saved.branch, None);
        assert_eq!(saved.skipped, vec!["nested".to_string()]);
    }

    #[test]
    fn an_unborn_nested_repository_is_named_once_whichever_git_reports_it() {
        // Git before 2.53 prints one line for a nested repository with no commit.
        assert_eq!(
            unreadable_paths("error: 'nested/' does not have a commit checked out\n"),
            vec!["nested"]
        );
        // Git 2.53 and later adds a second line for the same folder.
        assert_eq!(
            unreadable_paths(
                "error: 'nested/' does not have a commit checked out\n\
                 error: unable to index file 'nested/'\n"
            ),
            vec!["nested"]
        );
        // Several folders, old and new forms mixed, keep the order git reported them in.
        assert_eq!(
            unreadable_paths(
                "error: 'b/' does not have a commit checked out\n\
                 error: 'a/deep/' does not have a commit checked out\n\
                 error: unable to index file 'a/deep/'\n\
                 warning: could not open directory 'locked/': Permission denied\n\
                 error: 'b/' does not have a commit checked out\n"
            ),
            vec!["b", "a/deep", "locked"]
        );
    }

    #[test]
    fn an_unborn_nested_repository_with_an_odd_name_is_read_as_git_printed_it() {
        // Git prints these names as they are, between single quotes, with no escaping: the
        // lines below are what Git 2.43 wrote for folders with these names.
        let stderr = "error: 'qu'ote/' does not have a commit checked out\n\
            error: 'tab\tx/' does not have a commit checked out\n\
            error: 'we\"ird\\\nname/' does not have a commit checked out\n\
            error: '\"quoted\\040name\"/' does not have a commit checked out\n";
        assert_eq!(
            unreadable_paths(stderr),
            vec!["qu'ote", "tab\tx", "we\"ird\\\nname", "\"quoted\\040name\""]
        );
        // A name that itself holds the message's wording still ends at the real closing quote.
        assert_eq!(
            unreadable_paths(
                "error: 'a' does not have a commit checked out/' does not have a commit checked out\n"
            ),
            vec!["a' does not have a commit checked out"]
        );
        // Another error that opens the same way names no skipped path and hides none after it.
        assert_eq!(
            unreadable_paths(
                "error: 'x' is not something git can add\n\
                 error: 'nested/' does not have a commit checked out\n"
            ),
            vec!["nested"]
        );
    }

    #[test]
    fn a_name_whose_second_line_reads_like_a_git_message_is_kept_whole() {
        // What Git 2.43 wrote for a folder named `docs`, a newline, `warning: draft`.
        assert_eq!(
            unreadable_paths("error: 'docs\nwarning: draft/' does not have a commit checked out\n"),
            vec!["docs\nwarning: draft"]
        );
        // Git 2.53 names the same folder a second time.
        assert_eq!(
            unreadable_paths(
                "error: 'docs\nwarning: draft/' does not have a commit checked out\n\
                 error: unable to index file 'docs\nwarning: draft/'\n"
            ),
            vec!["docs\nwarning: draft"]
        );
        // The same holds for the other ways a message starts, and among other folders.
        assert_eq!(
            unreadable_paths(
                "error: 'a/' does not have a commit checked out\n\
                 error: 'notes\nerror: old\nfatal: gone/' does not have a commit checked out\n\
                 error: unable to index file 'notes\nerror: old\nfatal: gone/'\n\
                 warning: could not open directory 'locked\nwarning: x/': Permission denied\n\
                 error: 'b/' does not have a commit checked out\n"
            ),
            vec![
                "a",
                "notes\nerror: old\nfatal: gone",
                "locked\nwarning: x",
                "b"
            ]
        );
        // Only a line that opens one of git's messages about a skipped path starts a new one.
        assert_eq!(
            unreadable_paths(
                "error: 'x' is not something git can add\n\
                 warning: could not open directory 'locked/': Permission denied\n"
            ),
            vec!["locked"]
        );
    }

    // These names cannot be made on Windows; the parser cases above cover them everywhere.
    #[cfg(unix)]
    #[test]
    fn real_git_names_each_odd_unborn_nested_repository_once() {
        let (_temp, repo, tree) = fixture();
        fs::write(tree.join("work.txt"), "kept\n").unwrap();
        let names = [
            "nested",
            "qu'ote",
            "we\"ird\\\nname",
            "docs\nwarning: draft",
        ];
        for name in names {
            let nested = tree.join(name);
            fs::create_dir(&nested).unwrap();
            git(&nested, &["init", "-q"]);
        }
        let saved = save_uncommitted(&tree, "agent-saved", "saved work").unwrap();
        let mut skipped = saved.skipped.clone();
        skipped.sort();
        let mut expected: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
        expected.sort();
        assert_eq!(skipped, expected);
        // The commit's message names each folder once, with its newline made visible.
        let branch = saved.branch.clone().expect("the readable work is saved");
        let body = git(&repo, &["log", "-1", "--format=%B", &branch]);
        let shown = [
            "nested",
            "qu'ote",
            "we\"ird\\\\nname",
            "docs\\nwarning: draft",
        ];
        for line in shown {
            assert_eq!(body.lines().filter(|l| *l == line).count(), 1, "{body}");
        }
        // So does the note the journal gets.
        let note = saved.skipped_note().unwrap();
        assert!(note.starts_with("git could not add 4 paths"), "{note}");
        for name in shown {
            assert_eq!(note.matches(name).count(), 1, "{note}");
        }
        let files = git(&repo, &["ls-tree", "-r", "--name-only", &branch]);
        assert_eq!(files.lines().filter(|f| *f == "work.txt").count(), 1);
        assert!(!files.contains("nested"), "{files}");
    }

    #[test]
    fn unreadable_paths_are_read_from_gits_messages_even_with_odd_names() {
        let stderr = "warning: could not open directory 'locked/': Permission denied\n\
            error: open(\"we'ird\nname\"): Permission denied\n\
            error: unable to index file 'we'ird\nname'\n\
            error: 'sub/' does not have a commit checked out\n\
            error: unable to index file 'sub/'\n\
            fatal: adding files failed\n";
        assert_eq!(
            unreadable_paths(stderr),
            vec!["locked", "we'ird\nname", "sub"]
        );
        assert!(unreadable_paths("").is_empty());
        let note = SavedWork {
            branch: None,
            skipped: (0..7)
                .map(|n| format!("f{n}"))
                .chain(["a\nb".into()])
                .collect(),
            doubts: Vec::new(),
        }
        .skipped_note()
        .unwrap();
        assert_eq!(
            note,
            "git could not add 8 paths, which are not saved and are still in the worktree: f0, f1, f2, f3, f4, and 3 more"
        );
        assert_eq!(listed(&["a\nb".into()], 5, ", "), "a\\nb");
    }

    #[test]
    fn a_filter_the_repository_configures_does_not_run_but_the_users_own_does() {
        let (temp, repo, tree) = fixture();
        let marker = temp.path().join("filter-ran");
        let script = temp.path().join("filter.sh");
        fs::write(
            &script,
            format!("#!/bin/sh\ntouch '{}'\ncat\n", marker.display()),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        }
        // What an agent could write: a filter for every file, in both forms, required.
        let program = script.to_str().unwrap();
        git(&repo, &["config", "filter.agentfilter.clean", program]);
        git(&repo, &["config", "filter.agentfilter.process", program]);
        git(&repo, &["config", "filter.agentfilter.required", "true"]);
        git(&repo, &["config", "filter.spaced name.clean", program]);
        fs::write(
            tree.join(".gitattributes"),
            "* filter=agentfilter\n*.sp filter=spaced\\ name\n*.up filter=upper\n",
        )
        .unwrap();
        // A filter of the user's own configuration, as Git LFS installs one, still runs.
        let global = temp.path().join("user.gitconfig");
        fs::write(&global, "[filter \"upper\"]\n\tclean = tr a-z A-Z\n").unwrap();
        let env = [("GIT_CONFIG_GLOBAL", global.as_os_str())];
        let folder = Folder {
            path: &tree,
            env: &env,
        };
        fs::write(tree.join("new.txt"), "raw\n").unwrap();
        fs::write(tree.join("odd.sp"), "raw\n").unwrap();
        fs::write(tree.join("shout.up"), "quiet\n").unwrap();
        let saved = save_in(&folder, "agent-saved", "m").unwrap();
        assert!(!marker.exists(), "a filter the repository names ran");
        let branch = saved.branch.expect("the work is saved");
        assert!(saved.skipped.is_empty(), "{:?}", saved.skipped);
        assert_eq!(git(&repo, &["show", &format!("{branch}:new.txt")]), "raw");
        assert_eq!(git(&repo, &["show", &format!("{branch}:odd.sp")]), "raw");
        assert_eq!(
            git(&repo, &["show", &format!("{branch}:shout.up")]),
            "QUIET"
        );
        // The repository's settings are as the agent left them.
        assert_eq!(
            raw_git(&repo, &["config", "filter.agentfilter.clean"]),
            program
        );
    }

    #[test]
    fn a_required_filter_with_no_clean_command_does_not_stop_the_save() {
        let (_temp, repo, tree) = fixture();
        // Git refuses to add a file whose required filter has no clean command, even with
        // --ignore-errors, so the whole save would fail.
        git(&repo, &["config", "filter.x.required", "true"]);
        git(&repo, &["config", "filter.x.smudge", "cat"]);
        fs::write(tree.join(".gitattributes"), "* filter=x\n").unwrap();
        fs::write(tree.join("new.txt"), "raw\n").unwrap();
        let folder = Folder {
            path: &tree,
            env: &[],
        };
        let saved = save_in(&folder, "agent-saved", "m").unwrap();
        let branch = saved.branch.expect("the work is saved");
        assert!(saved.skipped.is_empty(), "{:?}", saved.skipped);
        assert_eq!(git(&repo, &["show", &format!("{branch}:new.txt")]), "raw");
    }

    #[test]
    fn a_staged_file_git_ignores_is_saved_as_it_is_on_disk() {
        let (temp, repo, tree) = fixture();
        fs::write(tree.join(".gitignore"), "*.env\n").unwrap();
        write(&tree, &["gen/kept.env", "gen/gone.env", "old/moved.env"]);
        git(&tree, &["add", "-f", "gen", "old"]);
        fs::write(tree.join("gen/kept.env"), "newer\n").unwrap();
        fs::remove_file(tree.join("gen/gone.env")).unwrap();
        // The staged path is still there to read, but outside the worktree.
        let outside = temp.path().join("outside");
        fs::rename(tree.join("old"), &outside).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, tree.join("old")).unwrap();
        // Nobody staged this one.
        write(&tree, &["gen/own.env"]);
        let status = git(&tree, &["status", "--porcelain"]);
        let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
        // One is gone, and nothing says so. The other one can still be found.
        #[cfg(unix)]
        assert_eq!(saved.skipped, ["old/moved.env"]);
        let mut files = saved_files(&repo, &saved.branch.unwrap());
        files.retain(|file| file != "old");
        assert_eq!(files, ["gen/kept.env"]);
        assert_eq!(git(&repo, &["show", "agent-saved:gen/kept.env"]), "newer");
        // What the agent staged is still staged.
        assert_eq!(git(&tree, &["status", "--porcelain"]), status);
        assert_eq!(git(&tree, &["show", ":gen/gone.env"]), "x");
    }

    /// A repository with one commit, which holds `work.txt`.
    fn repository(folder: &Path) {
        fs::create_dir(folder).unwrap();
        git(folder, &["init", "-q"]);
        git(folder, &["config", "user.name", "Agent"]);
        git(folder, &["config", "user.email", "agent@example.invalid"]);
        write(folder, &["work.txt"]);
        git(folder, &["add", "."]);
        git(folder, &["commit", "-q", "-m", "work"]);
    }
    /// [`repository`] that the worktree's commit names, as it names a submodule.
    fn submodule(tree: &Path) -> PathBuf {
        let sub = tree.join("sub");
        repository(&sub);
        git(tree, &["add", "sub"]);
        git(tree, &["commit", "-q", "-m", "sub"]);
        sub
    }
    const SUB: &str = "sub (a submodule or another repository)";
    const TOOL: &str = "tool (a submodule or another repository)";

    #[test]
    fn files_in_the_place_of_a_submodule_are_saved() {
        let (_temp, repo, tree) = fixture();
        fs::remove_dir_all(submodule(&tree)).unwrap();
        git(&tree, &["rm", "-q", "--cached", "sub"]);
        write(&tree, &["sub/new.txt", "sub/staged.txt", "secret.env"]);
        git(&tree, &["add", "-f", "sub/staged.txt", "secret.env"]);
        let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
        assert_eq!(saved.skipped_note(), None);
        assert_eq!(
            saved_files(&repo, "agent-saved"),
            ["secret.env", "sub/new.txt", "sub/staged.txt"]
        );
    }

    #[test]
    fn a_submodule_that_holds_more_than_its_commit_is_named() {
        type Change = fn(&Path);
        let changes: [(&str, Change); 5] = [
            ("nothing", |_| {}),
            ("a file nobody committed there", |sub| {
                write(sub, &["new.txt"])
            }),
            // As every new worktree has it.
            ("files without a repository", |sub| {
                fs::remove_dir_all(sub.join(".git")).unwrap();
            }),
            ("a repository git cannot read", |sub| {
                fs::remove_dir_all(sub.join(".git")).unwrap();
                fs::write(sub.join(".git"), "gitdir: /nowhere\n").unwrap();
            }),
            ("a submodule with such a file", |sub| {
                let inner = submodule(sub);
                write(&inner, &["new.txt"]);
                git(sub.parent().unwrap(), &["add", "sub"]);
                git(sub.parent().unwrap(), &["commit", "-q", "-m", "inner"]);
            }),
        ];
        for (name, change) in changes {
            let (_temp, _repo, tree) = fixture();
            change(&submodule(&tree));
            let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
            assert_eq!(saved.branch, None, "{name}");
            let expected: &[&str] = if name == "nothing" { &[] } else { &[SUB] };
            assert_eq!(saved.skipped, expected, "{name}");
        }
    }

    #[test]
    fn a_staged_file_in_a_folder_that_became_a_repository_is_named() {
        let (_temp, repo, tree) = fixture();
        write(&tree, &["pkg/a.txt"]);
        git(&tree, &["add", "."]);
        git(&tree, &["commit", "-q", "-m", "pkg"]);
        write(&tree, &["pkg/secret.env", "pkg/new.txt"]);
        git(&tree, &["add", "-f", "pkg/secret.env"]);
        git(&tree.join("pkg"), &["init", "-q"]);
        let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
        assert_eq!(saved.skipped, ["pkg/secret.env"]);
        let files = saved_files(&repo, "agent-saved");
        assert_eq!(files, ["pkg/a.txt", "pkg/new.txt"]);
    }

    #[test]
    fn staged_files_git_refuses_are_named_with_its_reason() {
        let (_temp, repo, tree) = fixture();
        fs::write(tree.join("secret.env"), "x\r\n").unwrap();
        git(&tree, &["add", "-f", "secret.env"]);
        write(&tree, &["new.txt"]);
        git(&tree, &["config", "core.autocrlf", "input"]);
        git(&tree, &["config", "core.safecrlf", "true"]);
        let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
        assert_eq!(saved_files(&repo, "agent-saved"), ["new.txt"]);
        assert_eq!(saved.skipped, ["secret.env"]);
        let note = saved.skipped_note().unwrap();
        assert!(note.contains("fatal: CRLF would be replaced"), "{note}");
    }

    #[cfg(unix)]
    #[test]
    fn a_repository_inside_the_folder_is_named_and_starts_no_program() {
        let (temp, repo, tree) = fixture();
        repository(&tree.join("tool"));
        let sub = submodule(&tree);
        // Its own configuration names a filter, which `git status` in it runs for this file.
        let marker = temp.path().join("filter-ran");
        let filter = format!("touch '{}'; cat", marker.display());
        git(&sub, &["config", "filter.agent.clean", &filter]);
        fs::write(sub.join(".gitattributes"), "* filter=agent\n").unwrap();
        fs::write(sub.join("work.txt"), "y\n").unwrap();
        let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
        assert!(!marker.exists(), "a program the submodule names ran");
        assert_eq!(saved.skipped, [SUB, TOOL]);
        // Only the id of a new commit in it is saved.
        git(&sub, &["commit", "-q", "--allow-empty", "-m", "more"]);
        let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
        let branch = saved.branch.as_deref().unwrap();
        assert_eq!(saved.skipped, [SUB, TOOL]);
        let message = git(&repo, &["log", "-1", "--format=%B", branch]);
        assert!(message.ends_with(&format!("\n{SUB}\n{TOOL}")), "{message}");
        assert_eq!(
            git(&repo, &["rev-parse", &format!("{branch}:sub")]),
            git(&sub, &["rev-parse", "HEAD"])
        );
    }

    #[test]
    fn what_lies_outside_a_sparse_checkout_is_not_left_out_without_a_word() {
        let (_temp, repo, tree) = fixture();
        write(&tree, &["in/f", "off/f"]);
        git(&tree, &["add", "."]);
        git(&tree, &["commit", "-q", "-m", "files"]);
        git(&tree, &["sparse-checkout", "set", "in"]);
        write(&tree, &["in/new", "off/new"]);
        let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
        assert!(saved_files(&repo, "agent-saved").contains(&"in/new".to_owned()));
        assert_eq!(saved.skipped, ["off/new"]);
        assert_eq!(saved.doubts, Vec::<String>::new());
        // Git passes over an edit there and exits with 0.
        fs::remove_file(tree.join("off/new")).unwrap();
        fs::write(tree.join("off/f"), "edited\n").unwrap();
        let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
        assert_eq!(saved.skipped, ["off/f"]);
    }

    #[cfg(unix)]
    #[test]
    fn an_object_a_partial_clone_lacks_is_not_fetched_and_does_not_stop_the_save() {
        let (temp, repo, tree) = fixture();
        write(&tree, &["d/in"]);
        fs::write(tree.join("d/off"), "elsewhere\n").unwrap();
        git(&tree, &["add", "."]);
        git(&tree, &["commit", "-q", "-m", "files"]);
        // A sparse checkout of one file.
        git(&tree, &["config", "core.sparseCheckout", "true"]);
        git(&tree, &["config", "core.sparseCheckoutCone", "false"]);
        let data = PathBuf::from(git(&tree, &["rev-parse", "--absolute-git-dir"]));
        fs::create_dir_all(data.join("info")).unwrap();
        fs::write(data.join("info/sparse-checkout"), "/d/in\n").unwrap();
        git(&tree, &["read-tree", "-m", "-u", "HEAD"]);
        assert!(!tree.join("d/off").exists());
        let lacks = git(&tree, &["rev-parse", "HEAD:d/off"]);
        let (folder, file) = lacks.split_at(2);
        fs::remove_file(repo.join(".git/objects").join(folder).join(file)).unwrap();
        // What an agent could write: a remote to fetch the object from that is a program.
        let marker = temp.path().join("fetch-ran");
        for (name, value) in [
            ("core.repositoryFormatVersion", "1"),
            ("extensions.partialClone", "agent"),
            ("remote.agent.promisor", "true"),
            (
                "remote.agent.url",
                &format!("ext::touch {}", marker.display()),
            ),
            ("protocol.ext.allow", "always"),
        ] {
            git(&repo, &["config", name, value]);
        }
        write(&tree, &["d/new"]);
        fs::write(tree.join("d/in"), "edited\n").unwrap();
        let saved = save_uncommitted(&tree, "agent-saved", "m");
        assert!(!marker.exists(), "the program of the remote ran");
        assert_eq!(saved.unwrap().branch.as_deref(), Some("agent-saved"));
        assert_eq!(git(&repo, &["show", "agent-saved:d/in"]), "edited");
        assert_eq!(git(&repo, &["rev-parse", "agent-saved:d/off"]), lacks);
    }

    // Elsewhere a path is too long before the command line is.
    #[cfg(target_os = "linux")]
    #[test]
    fn more_build_output_than_a_command_line_holds_does_not_stop_the_save() {
        let (_temp, repo, tree) = fixture();
        let deep = vec!["d".repeat(240); 14].join("/");
        for number in 0..700 {
            write(&tree, &[&format!("{deep}/{number}/__pycache__/a.pyc")]);
        }
        write(&tree, &["notes.txt"]);
        let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
        assert_eq!(saved_files(&repo, &saved.branch.unwrap()), ["notes.txt"]);
    }

    #[test]
    fn saves_of_one_folder_at_the_same_time_do_not_mix() {
        let (_temp, repo, tree) = fixture();
        for number in 0..300 {
            fs::write(tree.join(format!("f{number}")), format!("{number}")).unwrap();
        }
        let start = std::sync::Barrier::new(4);
        let results: Vec<_> = std::thread::scope(|scope| {
            let save = |number: usize| {
                start.wait();
                save_uncommitted(&tree, &format!("saved-{number}"), "m")
            };
            let running: Vec<_> = (0..4).map(|n| scope.spawn(move || save(n))).collect();
            running.into_iter().map(|r| r.join().unwrap()).collect()
        });
        for (number, saved) in results.into_iter().enumerate() {
            let branch = saved.unwrap().branch.expect("the work is saved");
            assert_eq!(branch, format!("saved-{number}"));
            assert_eq!(saved_files(&repo, &branch).len(), 300);
        }
    }
}
