//! What a removal of a worktree deletes and `git status` does not show.

use super::{
    join::{repositories, set_aside},
    manage::{os_path, unfinished_operation},
    save::{filled_submodules, listed},
    *,
};
use std::collections::BTreeSet;

/// How many paths one line names.
const NAMED: usize = 5;

/// Work in this folder that nothing brings back once it is deleted. A question that Git cannot
/// answer counts as well.
pub(super) fn unseen(folder: &Path) -> Vec<String> {
    let named = |what: &str, paths: Vec<String>| {
        (!paths.is_empty()).then(|| format!("{what}: {}", listed(&paths, NAMED, ", ")))
    };
    let submodules = filled_submodules(folder);
    let (mut nested, mut left) = (Vec::new(), usize::MAX);
    let nested = repositories(folder, PathBuf::new(), &mut left, &mut nested).map(|()| {
        let known = |path: &String| submodules.as_ref().is_ok_and(|known| known.contains(path));
        nested.retain(|path| !known(path));
        named("another repository or worktree in it", nested)
    });
    let submodules =
        submodules.map(|paths| named("files in a submodule, which git status may not show", paths));
    let marked = overlooked(folder).map(|mut files| {
        // A sparse checkout leaves files out. Nothing is lost with those.
        files.retain(|file| present(&folder.join(file)));
        let files = files.iter().map(|file| file.display().to_string());
        named(
            "files whose changes git status does not show, because Git was told to overlook them",
            files.collect(),
        )
    });
    let operation = unfinished_operation(folder)
        .map(|what| what.map(|what| format!("{what} is not finished in it")));
    let changes = git_data(folder).map(|data| {
        let changes = set_aside(&data);
        (!changes.is_empty()).then(|| changes.join("; "))
    });
    // Git keeps these in the folder's own data.
    let args = [
        "for-each-ref",
        "--format=%(refname) at %(objectname)",
        "refs/worktree",
        "refs/bisect",
        "refs/rewritten",
    ];
    let refs = text(folder, &args.map(OsStr::new)).map(|refs| {
        let refs = refs.lines().map(String::from);
        named("refs that only this folder has", refs.collect())
    });
    let mut found: Vec<String> = [submodules, nested, marked, operation, changes, refs]
        .into_iter()
        .filter_map(|found| {
            found
                .unwrap_or_else(|e| Some(format!("cannot tell what git status does not show: {e}")))
        })
        .collect();
    // One fault can keep Git from answering several questions.
    found.dedup();
    found
}

/// The files Git was told to overlook changes to, and those a sparse checkout leaves out.
pub(super) fn overlooked(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let files = checked(folder, &["ls-files", "-v", "-z"].map(OsStr::new))?;
    let marked = |file: &&[u8]| {
        file.first()
            .is_some_and(|&b| b == b'S' || b.is_ascii_lowercase())
    };
    let files = files.split(|&b| b == 0).filter(marked);
    Ok(files
        .filter_map(|file| file.get(2..))
        .map(os_path)
        .collect())
}

/// One line for each commit that was checked out in this folder and that no branch holds. Git
/// keeps such a commit for some weeks, but only the log that goes with the folder names it. A
/// commit that another one in the list contains is left out.
pub(super) fn loose_commits(folder: &Path) -> Vec<String> {
    let find = || {
        let log = match fs::read(git_data(folder)?.join("logs/HEAD")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            log => log.map_err(|e| e.to_string())?,
        };
        let log = String::from_utf8_lossy(&log);
        let ids = log.lines().flat_map(|line| line.split(' ').take(2));
        let ids = ids.filter(|id| valid_commit(id) && id.bytes().any(|b| b != b'0'));
        let ids: BTreeSet<&str> = ids.collect();
        // Git may have deleted some of them by now.
        let mut args = vec!["rev-list", "--ignore-missing", "--parents"];
        args.extend(ids);
        args.extend(["--not", "--all"]);
        let args: Vec<&OsStr> = args.into_iter().map(OsStr::new).collect();
        let found = text(folder, &args)?;
        let parents = found.lines().flat_map(|line| line.split(' ').skip(1));
        let parents: BTreeSet<&str> = parents.collect();
        let commits = found.lines().filter_map(|line| line.split(' ').next());
        let commits = commits.filter(|id| !parents.contains(id));
        Ok(commits
            .map(|id| format!("commit {id} is on no branch (git branch <name> {id} restores it)"))
            .collect())
    };
    find().unwrap_or_else(|e: String| {
        vec![format!(
            "cannot tell whether a commit on no branch is lost: {e}"
        )]
    })
}
