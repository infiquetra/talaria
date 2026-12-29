//! The submodules of a new worktree. Git leaves their folders empty, and Talaria does not fill
//! them: their addresses come with the code.

use std::path::{Component, Path};

use crate::worktree::git::safe_text;
use crate::worktree::prepare::{Calls, LOCAL};

/// Folders the notice names.
const NAMED: usize = 3;
/// Longest folder the notice shows whole.
const LONGEST: usize = 60;

/// One notice for the empty folders of submodules in `tree`. `None` without any.
pub(super) async fn notice(calls: &Calls<'_>, tree: &Path, is_foreign: bool) -> Option<String> {
    let list = tree.join(".gitmodules");
    if !list.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
        return None;
    }
    // Git reads the file, because a name in it can be quoted in ways of its own.
    let arguments = [
        "config",
        "--no-includes",
        "--file",
        ".gitmodules",
        "-z",
        "--get-regexp",
        r"^submodule\..*\.path$",
    ];
    let found = calls.read(tree, &arguments, LOCAL).await.ok()?;
    let folders: Vec<&str> = found
        .stdout
        .split('\0')
        .filter_map(|entry| entry.split_once('\n'))
        .map(|(_, folder)| folder)
        .filter(|folder| is_empty_folder(tree, folder))
        .collect();
    text(&folders, is_foreign)
}

fn is_empty_folder(tree: &Path, folder: &str) -> bool {
    let folder = Path::new(folder);
    let is_inside = folder
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    let place = tree.join(folder);
    is_inside
        && place.symlink_metadata().is_ok_and(|meta| meta.is_dir())
        && std::fs::read_dir(place).is_ok_and(|mut entries| entries.next().is_none())
}

fn text(folders: &[&str], is_foreign: bool) -> Option<String> {
    let mut named: Vec<String> = folders.iter().take(NAMED).map(|name| cut(name)).collect();
    if named.is_empty() {
        return None;
    }
    if folders.len() > NAMED {
        named.push(format!("{} more", folders.len() - NAMED));
    }
    let named = match named.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => named.join(""),
    };
    let first = if is_foreign {
        " Look at .gitmodules first: its addresses come with that code."
    } else {
        ""
    };
    Some(format!(
        "Submodules are empty in this worktree: {named}. Fill them there with git submodule \
         update --init.{first}"
    ))
}

fn cut(name: &str) -> String {
    let mut shown: String = name.chars().take(LONGEST).collect();
    if shown.len() < name.len() {
        shown.push('…');
    }
    safe_text(&shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_names_a_few_folders_and_counts_the_rest() {
        assert_eq!(text(&[], false), None);
        let one = text(&["vendor/lib"], false).unwrap();
        assert!(one.contains("worktree: vendor/lib. "), "{one}");
        assert!(one.ends_with("git submodule update --init."), "{one}");
        let many = text(&["a", "b", "c", "d", "e"], true).unwrap();
        assert!(many.contains(": a, b, c and 2 more. "), "{many}");
        assert!(many.contains("Look at .gitmodules first"), "{many}");
        let long = text(&[&"x".repeat(500), "e\u{1b}[31m"], false).unwrap();
        assert!(long.len() < 300 && !long.contains('\u{1b}'), "{long}");
    }
}
