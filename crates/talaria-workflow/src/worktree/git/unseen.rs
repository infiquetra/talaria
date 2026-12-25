//! What a removal of a worktree deletes and `git status` does not show.

use super::{
    aside::aside,
    join::{registered_folders, repositories, set_aside},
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

/// One line for each commit that was checked out in this folder and that no branch holds.
pub(super) fn loose_commits(folder: &Path) -> Vec<String> {
    git_data(folder)
        .and_then(|data| loose(&data, &[], &["--all"]))
        .unwrap_or_else(cannot_tell)
}

fn cannot_tell(e: String) -> Vec<String> {
    vec![format!(
        "cannot tell whether a commit on no branch is lost: {e}"
    )]
}

/// One line for each commit that `data`, what Git keeps for a folder, names in the log of HEAD or
/// by `tips`, and that nothing in `held` holds. Git keeps such a commit for some weeks, but only
/// this data names it. A commit that another one in the list contains is left out.
fn loose(data: &Path, tips: &[&str], held: &[&str]) -> Result<Vec<String>, String> {
    let log = match fs::read(data.join("logs/HEAD")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        log => log.map_err(|e| e.to_string())?,
    };
    let log = String::from_utf8_lossy(&log);
    let ids = log.lines().flat_map(|line| line.split(' ').take(2));
    let ids = ids.filter(|id| valid_commit(id) && id.bytes().any(|b| b != b'0'));
    let ids: BTreeSet<&str> = ids.collect();
    // Git may have deleted some of them by now.
    let mut args = vec!["rev-list", "--ignore-missing", "--parents"];
    args.extend(tips);
    args.extend(ids);
    args.push("--not");
    args.extend(held);
    let found = in_data(data, &args)?;
    let parents = found.lines().flat_map(|line| line.split(' ').skip(1));
    let parents: BTreeSet<&str> = parents.collect();
    let commits = found.lines().filter_map(|line| line.split(' ').next());
    let commits = commits.filter(|id| !parents.contains(id));
    Ok(commits
        .map(|id| format!("commit {id} is on no branch (git branch <name> {id} restores it)"))
        .collect())
}

/// What Git prints when it uses `data` without the folder that goes with it.
fn in_data(data: &Path, args: &[&str]) -> Result<String, String> {
    let mut all = vec![OsStr::new("--git-dir"), data.as_os_str()];
    all.extend(args.iter().map(OsStr::new));
    text(data, &all)
}

/// Work of a folder that is gone, or was moved without Git's knowledge, which only the data Git
/// still keeps for it can bring back.
pub(super) fn left_behind(repo: &Path, folder: &Path) -> Vec<String> {
    let find = || {
        let kept = GitWorktrees::common(repo)?.join("worktrees");
        // It can also have gone while a removal had set it aside.
        let places = [canonical(folder)?, canonical(&aside(folder))?];
        let mut found = Vec::new();
        for (at, name) in registered_folders(&kept)? {
            let data = kept.join(name);
            // Without these two Git had begun to delete the data, after the folder was judged.
            if !places.contains(&at)
                || !(present(&data.join("HEAD")) && present(&data.join("commondir")))
            {
                continue;
            }
            let own = [
                "HEAD",
                "--glob=refs/worktree",
                "--glob=refs/bisect",
                "--glob=refs/rewritten",
            ];
            found.extend(loose(&data, &own, &["--branches", "--tags", "--remotes"])?);
            found.extend(set_aside(&data));
            let staged = [
                "diff-index",
                "--cached",
                "--name-only",
                "--diff-filter=d",
                "HEAD",
            ];
            let staged: Vec<_> = in_data(&data, &staged)?.lines().map(String::from).collect();
            if !staged.is_empty() {
                found.push(format!(
                    "files were staged there: {}",
                    listed(&staged, NAMED, ", ")
                ));
            }
        }
        Ok(found)
    };
    let found = find().unwrap_or_else(cannot_tell).into_iter();
    found
        .map(|line| format!("the folder is missing, and {line}"))
        .collect()
}
