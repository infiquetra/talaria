//! Saving an agent worktree's uncommitted work to a branch without disturbing the worktree.
//!
//! The folder's own branch, index and files are left exactly as they are: the snapshot is
//! built in a temporary index file, written as a tree, committed with the folder's HEAD as its
//! parent and published under a new branch name. Nothing is stashed, staged or checked out.

use super::{
    manage::{classify_ignored, os_path},
    *,
};
use std::collections::BTreeMap;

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

fn git_text(folder: &Folder, args: &[&OsStr], env: &[(&str, &OsStr)]) -> Result<String, String> {
    let mut all = folder.env.to_vec();
    all.extend_from_slice(env);
    let output = run_with(folder.path, args, &all)?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        let message = reason(&output);
        Err(if message.is_empty() {
            format!("git exited with {}", output.status)
        } else {
            message
        })
    }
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

/// What one save did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavedWork {
    /// The branch that holds the snapshot, or `None` when nothing git could read differs from
    /// the folder's HEAD, new build output aside.
    pub branch: Option<String>,
    /// Paths git could not read (a file it may not open, a folder it may not list, a nested
    /// repository with no commit). They are not in the snapshot and stay in the folder.
    pub skipped: Vec<String>,
}

/// How many paths of a kind a saved commit's message names; the rest are counted.
const SKIPPED_IN_MESSAGE: usize = 50;
/// How many skipped paths a journal note names; the rest are counted.
const SKIPPED_IN_NOTE: usize = 5;

impl SavedWork {
    /// A plain clause naming the paths git could not read, or `None` when there are none.
    pub fn skipped_note(&self) -> Option<String> {
        if self.skipped.is_empty() {
            return None;
        }
        let n = self.skipped.len();
        Some(format!(
            "git could not read {n} path{}, which {} not saved and {} still in the worktree: {}",
            if n == 1 { "" } else { "s" },
            if n == 1 { "is" } else { "are" },
            if n == 1 { "is" } else { "are" },
            listed(&self.skipped, SKIPPED_IN_NOTE, ", ")
        ))
    }
}

/// The first `shown` of `paths`, control characters escaped, then a count of the rest.
fn listed(paths: &[String], shown: usize, separator: &str) -> String {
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
/// neither the folder's index nor its HEAD has a file. Paths are as git prints them. When git
/// cannot tell, nothing is left out.
fn build_output(folder: &Folder) -> Vec<Vec<u8>> {
    let new_paths = |more: &[&str]| -> Vec<Vec<u8>> {
        let mut args = vec!["ls-files", "-z", "--others", "--exclude-standard"];
        args.extend(more);
        let args: Vec<&OsStr> = args.into_iter().map(OsStr::new).collect();
        let listed = run_with(folder.path, &args, folder.env).and_then(success);
        let paths = listed.unwrap_or_default();
        paths.split(|&b| b == 0).map(<[u8]>::to_vec).collect()
    };
    // Named once, with a slash at the end, and not file by file.
    let mut folders = new_paths(&["--directory", "--with-tree=HEAD"]);
    folders.retain(|path| path.ends_with(b"/"));
    if folders.is_empty() {
        return folders;
    }
    let mut judged: BTreeMap<Vec<u8>, bool> = BTreeMap::new();
    for file in new_paths(&[]) {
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
    judged.into_keys().collect()
}

/// Save `folder`'s uncommitted changes, tracked and untracked (ignored files and new build
/// output stay out), as a commit on a new branch named `branch` (or `branch-2`, `branch-3` and
/// so on when that name is taken by other work). The branch is `None` when there is nothing to
/// save. When a branch of that series already holds exactly this work on this HEAD, its name is
/// returned and nothing new is made. A path git cannot read is left out, named in the commit's
/// message and in [`SavedWork::skipped`], and everything else is still saved; only a snapshot
/// that cannot be written at all fails the save.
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
    let index_name = format!("talaria-save-{}.index", std::process::id());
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
    let build_output = build_output(folder);
    let excluded: Vec<OsString> = build_output
        .iter()
        .map(|path| {
            let mut spec = OsString::from(":(exclude,literal)");
            spec.push(os_path(path.strip_suffix(b"/").unwrap_or(path)));
            spec
        })
        .collect();
    let mut skipped = Vec::new();
    let tree = (|| {
        // Every command on the temporary index goes through the shared repository hardening:
        // writing an index can re-read a racily clean file through its filter.
        let env = vec![("GIT_INDEX_FILE", index.as_os_str())];
        git_text(folder, &["read-tree".as_ref(), head.as_ref()], &env)?;
        let mut add_env = folder.env.to_vec();
        add_env.extend_from_slice(&env);
        add_env.push(("LC_ALL", OsStr::new("C")));
        let mut add = ["add", "--all", "--ignore-errors", "--", ":/"]
            .map(OsStr::new)
            .to_vec();
        add.extend(excluded.iter().map(OsString::as_os_str));
        let added = run_with(folder.path, &add, &add_env)?;
        // With --ignore-errors git indexes everything it can read and exits 1 when it could
        // not read something; the snapshot still holds the rest.
        skipped = unreadable_paths(&String::from_utf8_lossy(&added.stderr));
        if !added.status.success() && added.status.code() != Some(1) {
            let message = reason(&added);
            return Err(if message.is_empty() {
                format!("git exited with {}", added.status)
            } else {
                message
            });
        }
        git_text(folder, &["write-tree".as_ref()], &env)
    })();
    let _ = fs::remove_file(&index);
    let _ = fs::remove_file(index.with_extension("index.lock"));
    let tree = tree.map_err(|e| format!("cannot build a snapshot of the folder: {e}"))?;
    if tree == head_tree {
        return Ok(SavedWork {
            branch: None,
            skipped,
        });
    }
    let build_output: Vec<String> = build_output
        .iter()
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .collect();
    let mut message = message.to_owned();
    for (why, paths) in [
        ("Git could not read these paths", &skipped),
        ("These folders look like build output", &build_output),
    ] {
        if !paths.is_empty() {
            message.push_str(&format!(
                "\n\n{why}, so this commit does not hold them; they are still in the worktree:\n{}",
                listed(paths, SKIPPED_IN_MESSAGE, "\n")
            ));
        }
    }
    let saved = |name: String| SavedWork {
        branch: Some(name),
        skipped: skipped.clone(),
    };
    let neutral = [
        ("GIT_AUTHOR_NAME", OsStr::new(NEUTRAL_NAME)),
        ("GIT_AUTHOR_EMAIL", OsStr::new(NEUTRAL_EMAIL)),
        ("GIT_COMMITTER_NAME", OsStr::new(NEUTRAL_NAME)),
        ("GIT_COMMITTER_EMAIL", OsStr::new(NEUTRAL_EMAIL)),
    ];
    let identity: &[(&str, &OsStr)] = if identity_configured(folder) {
        &[]
    } else {
        &neutral
    };
    let mut commit: Option<String> = None;
    for number in 1_u64.. {
        let name = if number == 1 {
            branch.to_string()
        } else {
            format!("{branch}-{number}")
        };
        let reference = format!("refs/heads/{name}");
        let existing = git_text(
            folder,
            &[
                "rev-parse".as_ref(),
                "--verify".as_ref(),
                "--quiet".as_ref(),
                format!("{reference}^{{commit}}").as_ref(),
            ],
            &[],
        )
        .ok()
        .filter(|tip| !tip.is_empty());
        if let Some(tip) = existing {
            let same = git_text(
                folder,
                &[
                    "rev-parse".as_ref(),
                    format!("{tip}^{{tree}}").as_ref(),
                    format!("{tip}^").as_ref(),
                ],
                &[],
            )
            .is_ok_and(|both| both.lines().eq([tree.as_str(), head.as_str()]));
            if same {
                return Ok(saved(name));
            }
            continue;
        }
        let made = match &commit {
            Some(made) => made.clone(),
            None => {
                let made = git_text(
                    folder,
                    &[
                        "commit-tree".as_ref(),
                        "--no-gpg-sign".as_ref(),
                        tree.as_ref(),
                        "-p".as_ref(),
                        head.as_ref(),
                        "-m".as_ref(),
                        message.as_str().as_ref(),
                    ],
                    identity,
                )
                .map_err(|e| format!("cannot write the saved commit: {e}"))?;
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
            Err(_)
                if git_text(
                    folder,
                    &[
                        "rev-parse".as_ref(),
                        "--verify".as_ref(),
                        "--quiet".as_ref(),
                        reference.as_ref(),
                    ],
                    &[],
                )
                .is_ok_and(|tip| !tip.is_empty()) =>
            {
                continue;
            }
            Err(error) => return Err(format!("cannot create branch {name}: {error}")),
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
        let raw = tree.join(OsStr::from_bytes(b"caf\xe9"));
        write(&raw, &["__pycache__/c.pyc", "real.txt"]);
        let saved = save_uncommitted(&tree, "agent-saved", "m").unwrap();
        assert_eq!(saved.branch.as_deref(), Some("agent-saved"));
        assert_eq!(
            saved_files(&repo, "agent-saved"),
            [
                "a/real.txt",
                "\"caf\\351/real.txt\"",
                "link",
                "new/__pycache__"
            ]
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
            body.starts_with("saved work\n\nGit could not read these paths"),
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
        assert!(note.starts_with("git could not read 4 paths"), "{note}");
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
        }
        .skipped_note()
        .unwrap();
        assert_eq!(
            note,
            "git could not read 8 paths, which are not saved and are still in the worktree: f0, f1, f2, f3, f4, and 3 more"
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
}
