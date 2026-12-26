//! Which files differ between commits, or between a commit and the files of an agent's folder.

use std::{collections::BTreeSet, ffi::OsStr, path::Path};

use super::{checked, rev_list};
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

/// What somebody changed of what was `found`: in the files, which end as the commit `all`, and in the
/// commits `tips`, of which `head` is checked out.
pub(crate) fn names_since(
    folder: &Path,
    found: &Stand,
    all: &str,
    head: &str,
    tips: &[&str],
) -> Result<Names, String> {
    // Both have what was not committed, so what somebody else left like that is no difference.
    let mut names = names_between(folder, &[&found.all, all])?;
    let is_new = |tip: &&&str| **tip != found.head && !found.tips.iter().any(|old| old == **tip);
    let is_kept = rev_list(folder, &[&found.head], tips)?.is_empty();
    for tip in tips.iter().filter(is_new) {
        let mut on_tip = names_between(folder, &[&found.head, tip])?;
        // A commit that is not built on that one changes only what differs from where they parted.
        // Without a commit in common there is no such place. But if nothing has the commit that was
        // found any more, the one that is there now stands for it and must have all of it.
        if (is_kept || **tip != *head)
            && let Ok(own) = names_between(folder, &[&format!("{}...{tip}", found.head)])
        {
            on_tip.retain(|name| own.contains(name));
        }
        // To commit what was left there is no change of it.
        let from_all = names_between(folder, &[&found.all, tip])?;
        names.extend(on_tip.into_iter().filter(|name| from_all.contains(name)));
    }
    Ok(names)
}
