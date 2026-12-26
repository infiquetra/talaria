//! Which files differ between commits, or between a commit and the files of an agent's folder.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    path::Path,
};

use super::{
    checked, independent,
    join::{look, told},
};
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

/// What a join gives that takes these commits.
struct Joined {
    commit: String,
    /// The files that it cannot put together, with the versions that are at odds.
    conflicts: BTreeMap<String, Names>,
    /// Commits that have nothing in common with the rest.
    apart: Vec<String>,
}

fn joined(folder: &Path, tips: &BTreeSet<&str>) -> Result<Joined, String> {
    let tips: Vec<&str> = tips.iter().copied().collect();
    let mut tips = independent(folder, &tips)?.into_iter();
    let mut all = Joined {
        commit: tips.next().ok_or("nothing is checked out there")?,
        conflicts: BTreeMap::new(),
        apart: Vec::new(),
    };
    for tip in tips {
        // Such a program, whoever names it, can keep one side and call that a merge.
        let programs = ["config", "--get-regexp", r"^merge\..*\.driver$"];
        if look(folder, &programs)?.status.code() != Some(1) {
            return Err(
                "there is more than one branch, and Git is set up to merge with a program".into(),
            );
        }
        if look(folder, &["merge-base", &all.commit, &tip])?
            .status
            .code()
            == Some(1)
        {
            all.apart.push(tip);
            continue;
        }
        let merge = ["merge-tree", "--write-tree", "-z", "--no-messages"];
        let merged = look(folder, &[&merge[..], &[&all.commit, &tip]].concat())?;
        if !matches!(merged.status.code(), Some(0 | 1)) {
            let why = String::from_utf8_lossy(&merged.stderr);
            return Err(format!(
                "there is more than one branch, and to compare them Git 2.38 or newer is needed: {}",
                why.trim()
            ));
        }
        let text = String::from_utf8_lossy(&merged.stdout).into_owned();
        let mut parts = text.split('\0').filter(|part| !part.is_empty());
        let tree = parts.next().ok_or("Git gave no merge")?;
        for part in parts {
            let (version, name) = part.split_once('\t').ok_or("Git gave no name")?;
            // Which side a version is on says nothing.
            let (version, side) = version.rsplit_once(' ').ok_or("Git gave no side")?;
            let version = format!("{version} {}", side == "1");
            let versions = all.conflicts.entry(name.to_owned()).or_default();
            versions.insert(version);
        }
        let own = [
            "-c",
            "user.name=talaria",
            "-c",
            "user.email=talaria@localhost",
        ];
        let commit = [
            "commit-tree",
            tree,
            "-p",
            &all.commit,
            "-p",
            &tip,
            "-m",
            "both",
        ];
        let commit = told(folder, &[&own[..], &commit].concat())?;
        all.commit = commit.trim().to_owned();
    }
    Ok(all)
}

/// What somebody changed of what was `found`: in the files, which end as the commit `all`, and in what
/// a join takes from there, which are the commits `tips`. `head` is checked out.
pub(crate) fn names_since(
    folder: &Path,
    found: &Stand,
    all: &str,
    head: &str,
    tips: &[&str],
) -> Result<Names, String> {
    // Both have what was not committed, so what somebody else left like that is no difference.
    let mut names = names_between(folder, &[&found.all, all])?;
    let before = found.tips.iter().chain([&found.head]).map(String::as_str);
    let before: BTreeSet<&str> = before.collect();
    let now: BTreeSet<&str> = tips.iter().copied().chain([head]).collect();
    if before == now {
        return Ok(names);
    }
    let (before, now) = (joined(folder, &before)?, joined(folder, &now)?);
    let mut taken = names_between(folder, &[&before.commit, &now.commit])?;
    // To commit what was left there is no change of it.
    let left = names_between(folder, &[&found.head, &found.all])?;
    let not_as_left = names_between(folder, &[&found.all, &now.commit])?;
    let elsewhere = names_between(folder, &[&before.commit, &found.head])?;
    taken.retain(|name| {
        !left.contains(name) || not_as_left.contains(name) || elsewhere.contains(name)
    });
    // Two versions are written into such a file with the names of the commits.
    for name in before.conflicts.keys().chain(now.conflicts.keys()) {
        match before.conflicts.get(name) == now.conflicts.get(name) {
            true => taken.remove(name),
            false => taken.insert(name.clone()),
        };
    }
    names.extend(taken);
    for (ours, theirs) in [(&before, &now), (&now, &before)] {
        for tip in ours.apart.iter().filter(|tip| !theirs.apart.contains(tip)) {
            names.extend(names_between(folder, &[&theirs.commit, tip])?);
        }
    }
    Ok(names)
}
