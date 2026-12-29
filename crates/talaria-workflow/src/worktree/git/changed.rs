//! What a piece of a swarm changed in its folder.

use std::{collections::BTreeMap, ffi::OsStr, path::Path};

use super::{checked, run, success};

/// What `git diff-tree` says of a file: its mode and its object before and after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Change {
    pub(super) old_mode: String,
    pub(super) mode: String,
    pub(super) object: String,
}
pub(super) type Changes = BTreeMap<Vec<u8>, Change>;

/// How the files of two commits differ. A file that moved is gone in one place and new in another.
pub(super) fn changes(repo: &Path, from: &str, to: &str) -> Result<Changes, String> {
    let args = [
        "diff-tree",
        "-r",
        "-z",
        "--raw",
        "--no-renames",
        "--no-abbrev",
        // The project can say that Git shall not tell of its submodules.
        "--ignore-submodules=none",
        from,
        to,
    ];
    raw(&checked(repo, &args.map(OsStr::new))?)
}

/// What Git told with `--raw -z`.
pub(super) fn raw(told: &[u8]) -> Result<Changes, String> {
    let mut fields = told
        .split(|&byte| byte == 0)
        .filter(|field| !field.is_empty());
    let mut changes = Changes::new();
    while let (Some(what), Some(path)) = (fields.next(), fields.next()) {
        let what = String::from_utf8_lossy(what);
        let mut words = what.trim_start_matches(':').split(' ');
        let (Some(old_mode), Some(mode), _, Some(object)) =
            (words.next(), words.next(), words.next(), words.next())
        else {
            return Err(format!("git told {what:?} of a changed file"));
        };
        let change = Change {
            old_mode: old_mode.into(),
            mode: mode.into(),
            object: object.into(),
        };
        changes.insert(path.to_vec(), change);
    }
    Ok(changes)
}

/// Whether one path is the other or lies in it.
pub(super) fn meet(one: &[u8], other: &[u8]) -> bool {
    let holds = |folder: &[u8], path: &[u8]| {
        path.strip_prefix(folder)
            .is_some_and(|rest| rest.is_empty() || rest[0] == b'/')
    };
    holds(one, other) || holds(other, one)
}

/// The paths of `own` that meet one of `others`.
pub(super) fn clash(own: &Changes, others: &Changes) -> Vec<Vec<u8>> {
    let clash = own
        .keys()
        .filter(|path| others.keys().any(|other| meet(path, other)));
    clash.cloned().collect()
}

/// What a piece did that began at one commit and ended at another.
#[derive(Debug)]
pub(crate) struct Own {
    pub(super) changes: Changes,
    /// Those of them that others had changed before the piece began, on a line of commits that it
    /// left. Its worker may never have seen what they did.
    pub(super) unseen: Vec<Vec<u8>>,
}

impl Own {
    pub(crate) fn files(&self) -> impl Iterator<Item = String> + '_ {
        let names = self.changes.keys();
        names.map(|name| String::from_utf8_lossy(name).into_owned())
    }
}

/// What a piece that began at `base` changed until `all`. Its worker may have gone back to an older
/// commit, such as the main branch, or have merged joined work that is newer than `base`. A file
/// that is still as it was there is then no change, although others had changed it.
/// `line` are commits and branches with joined work.
///
/// `None` if the two have no commit in common, so nobody can tell.
pub(crate) fn own_changes(
    repo: &Path,
    base: &str,
    line: &[String],
    all: &str,
) -> Result<Option<Own>, String> {
    // The newest commit that the piece has in common with any of the others.
    let line = line.iter().map(String::as_str);
    let args = ["merge-base", all, base].into_iter().chain(line);
    let args: Vec<&OsStr> = args.map(OsStr::new).collect();
    let fork = run(repo, &args)?;
    if fork.status.code() == Some(1) {
        return Ok(None);
    }
    let fork = success(fork)?;
    let fork = String::from_utf8_lossy(&fork).trim().to_owned();
    let mut own = changes(repo, base, all)?;
    let mut unseen = Vec::new();
    if fork != base {
        let since = changes(repo, &fork, all)?;
        own.retain(|path, _| since.contains_key(path));
        unseen = clash(&own, &changes(repo, &fork, base)?);
    }
    Ok(Some(Own {
        changes: own,
        unseen,
    }))
}

/// Why nobody can tell what a piece changed.
pub(crate) const NOTHING_IN_COMMON: &str =
    "its commits have none in common with the work that it began with";
