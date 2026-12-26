//! Which files differ between commits, or between a commit and the files of an agent's folder.

use std::{collections::BTreeSet, ffi::OsStr, path::Path};

use super::checked;
use crate::swarm::files::Stand;

type Names = BTreeSet<String>;

fn read(folder: &Path, args: &[&str]) -> Result<Names, String> {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    let names = checked(folder, &args)?;
    let names = names.split(|byte| *byte == 0);
    let names = names.filter(|name| !name.is_empty());
    Ok(names
        .map(|name| String::from_utf8_lossy(name).into_owned())
        .collect())
}

/// What differs between two commits, or between one and the files in the folder.
pub(crate) fn names_between(folder: &Path, commits: &[&str]) -> Result<Names, String> {
    // Git would look into a repository inside this one, and run the programs that it names.
    let diff = [
        "diff",
        "--name-only",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        "--ignore-submodules=dirty",
    ];
    read(folder, &[&diff[..], commits, &["--"]].concat())
}

/// The new files in the folder, without what `.gitignore` leaves out.
pub(crate) fn new_names(folder: &Path) -> Result<Names, String> {
    read(
        folder,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )
}

/// What each of these commits changed, a merge for each of the commits that it joins.
pub(crate) fn names_of(folder: &Path, commits: &[&str]) -> Result<Names, String> {
    let log = [
        "log",
        "--no-walk=unsorted",
        "-m",
        "--format=",
        "--name-only",
        "-z",
        "--no-renames",
        "--no-ext-diff",
    ];
    let mut names = Names::new();
    // A command line has only so much room.
    for commits in commits.chunks(500) {
        names.extend(read(folder, &[&log[..], commits, &["--"]].concat())?);
    }
    Ok(names)
}

/// What somebody changed of what was `found`: in the files, which end as the commit `all`, and in the
/// commit `head` that is checked out.
pub(crate) fn names_since(
    folder: &Path,
    found: &Stand,
    all: &str,
    head: &str,
) -> Result<Names, String> {
    // Both have what was not committed, so what somebody else left like that is no difference.
    let mut names = names_between(folder, &[&found.all, all])?;
    // To commit what was left there is no change of it.
    let not_as_left = names_between(folder, &[&found.all, head])?;
    let committed = names_between(folder, &[&found.head, head])?;
    names.extend(committed.intersection(&not_as_left).cloned());
    Ok(names)
}
