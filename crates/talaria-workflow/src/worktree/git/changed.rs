//! Which files differ between two commits.

use std::{collections::BTreeSet, ffi::OsStr, path::Path};

use super::checked;

/// The files in which two commits differ. One that moved is in both places.
pub(crate) fn names_between(repo: &Path, from: &str, to: &str) -> Result<BTreeSet<String>, String> {
    let args = [
        "diff-tree",
        "-r",
        "-z",
        "--name-only",
        "--no-renames",
        from,
        to,
    ];
    let names = checked(repo, &args.map(OsStr::new))?;
    let names = names.split(|byte| *byte == 0);
    let names = names.filter(|name| !name.is_empty());
    Ok(names
        .map(|name| String::from_utf8_lossy(name).into_owned())
        .collect())
}
