//! Which files a swarm may change, and who has them. A path is a file inside the project, or a
//! folder with everything in it if it ends in `/`. There are no patterns: whether two of them mean
//! the same file can depend on files that do not exist yet.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::state::Piece;

/// What a charter says about files. Without it a swarm only investigates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Files {
    pub allowed: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub off_limits: Vec<String>,
}

/// What a piece changed until its turn ended: how its folder differs from the commit that it is
/// compared with.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Changed {
    pub files: Vec<String>,
    /// The commit with everything, also what was not committed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub all: Option<String>,
    /// Why there can be more than these.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unknown: Option<String>,
}

/// The folder of a turn that may change files. It belongs to the piece and not to the turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Home {
    /// The call that it was made for, if that was an earlier try.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    /// The commit that the work is compared with, if that is not the one where the turn begins: the
    /// check failed with this work, and it goes on from there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// What the piece may change.
    pub files: Vec<String>,
}

impl Changed {
    /// Nobody can say what it is, because of `why`.
    pub(crate) fn unknown(why: String) -> Self {
        Self {
            unknown: Some(why),
            ..Self::default()
        }
    }
}

/// How many files a journal line has room for.
const MOST: usize = 500;
const MOST_BYTES: usize = 30_000;

/// `files` in a form that fits into a journal line, and whether that is all of them. If they are too
/// many, those in a folder of `owned` that are not `off_limits` are named by that folder.
pub(crate) fn fitting(
    files: BTreeSet<String>,
    owned: &[String],
    off_limits: &[String],
) -> (Vec<String>, bool) {
    let mut room = MOST_BYTES;
    let mut fits = |file: &String| {
        let left = room.checked_sub(file.len());
        room = left.unwrap_or_default();
        left.is_some()
    };
    let is_long = files.len() > MOST || files.iter().map(String::len).sum::<usize>() > MOST_BYTES;
    let short = |file: String| {
        let is_barred = off_limits.iter().any(|not| overlap(not, &file));
        let mut folders = owned.iter().filter(|path| path.ends_with('/'));
        let folder = folders.find(|path| is_long && !is_barred && covers(path, &file));
        folder.cloned().unwrap_or(file)
    };
    let files: BTreeSet<String> = files.into_iter().map(short).collect();
    let total = files.len();
    let files: Vec<_> = files.into_iter().take(MOST).take_while(&mut fits).collect();
    let is_whole = files.len() == total;
    (files, is_whole)
}

const LONGEST: usize = 500;
const MOST_FILES: usize = 100;

/// A path as everybody writes it from here on, or what is wrong with it.
pub(super) fn path(text: &str) -> Result<String, &'static str> {
    let text = text.trim();
    let path = text.strip_prefix("./").unwrap_or(text);
    let parts = || path.strip_suffix('/').unwrap_or(path).split('/');
    if path.chars().count() > LONGEST {
        Err("is too long")
    } else if path.contains(['*', '?']) {
        Err("is a pattern; name the file, or the folder with a / at the end")
    } else if path.contains(|c: char| c == '\\' || c.is_control()) {
        Err("has a backslash or a control character")
    } else if parts().any(|part| matches!(part, "" | "." | "..")) {
        Err("is no path inside the project")
    } else if parts().any(|part| part.eq_ignore_ascii_case(".git")) {
        Err("belongs to Git")
    } else {
        Ok(path.into())
    }
}

/// Some disks take `A.rs` and `a.rs` for one file.
fn plain(path: &str) -> String {
    path.to_lowercase()
}

fn folder(path: &str) -> String {
    format!("{}/", plain(path).trim_end_matches('/'))
}

/// Whether `other` is `path` or lies in it. Only a path that ends in `/` has something in it.
pub(crate) fn covers(path: &str, other: &str) -> bool {
    match path.ends_with('/') {
        true => folder(other).starts_with(&folder(path)),
        false => plain(path) == plain(other),
    }
}

/// The same for a path that somebody has to stay away from. A forgotten `/` must not open it.
fn bars(path: &str, other: &str) -> bool {
    folder(other).starts_with(&folder(path))
}

/// Whether a change of one can be a change of the other.
fn overlap(one: &str, other: &str) -> bool {
    bars(one, other) || bars(other, one)
}

/// The first of `ours` that somebody else has among `theirs`.
pub(super) fn shared<'a>(ours: &'a [String], theirs: &[String]) -> Option<&'a String> {
    ours.iter()
        .find(|our| theirs.iter().any(|their| overlap(our, their)))
}

/// All of them in one line. A worker can give a file any name, so they are quoted like its words.
pub fn all_names(files: &[String]) -> String {
    let names: Vec<String> = files.iter().map(|file| format!("`{file}`")).collect();
    names.join(", ")
}

/// As many of them as a reader needs who only has to know what it is about.
pub fn names(files: &[String]) -> String {
    let shown = all_names(&files[..files.len().min(20)]);
    match files.len().saturating_sub(20) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// Whether nobody else has a file of this piece: no piece that works or whose work has still to
/// land, and none that was handed out before it and waits.
pub(super) fn are_free(pieces: &[Piece], index: usize) -> bool {
    let piece = &pieces[index];
    let has_them = |(at, other): (usize, &Piece)| {
        at != index
            && other.result.is_none()
            && (other.start.is_some() || at < index)
            && shared(&piece.files, &other.files).is_some()
    };
    // Its own try goes on with what it has.
    piece.start.is_some() || !pieces.iter().enumerate().any(has_them)
}

/// How many files a piece can take that it was not given. Whoever changes more has left its work.
pub(super) const MOST_TAKEN: usize = 10;

/// What others have now, besides this piece: what works, or has still to land or to be mended.
pub(super) fn held_by_others(pieces: &[Piece], index: usize) -> impl Iterator<Item = &String> {
    let others = pieces.iter().enumerate();
    others
        .filter(move |(at, other)| *at != index && other.result.is_none() && other.start.is_some())
        .flat_map(|(_, other)| &other.files)
}

impl Files {
    /// Whether a piece can have these files as well, which it changed without being told to: a list
    /// that somebody made before the work often misses one, and only the work shows that.
    pub(super) fn can_take(&self, pieces: &[Piece], index: usize, files: &[String]) -> bool {
        let is_held = |file| held_by_others(pieces, index).any(|held| overlap(held, file));
        files.len() <= MOST_TAKEN
            && (files.iter()).all(|file| self.admits(file).is_ok() && !is_held(file))
    }

    /// The files that a piece asks for, or why it cannot have them.
    pub(super) fn wanted(&self, id: &str, files: &[String]) -> Result<Vec<String>, String> {
        let mut wanted: Vec<String> = Vec::new();
        for name in files {
            let file = path(name).and_then(|path| self.admits(&path).map(|()| path));
            wanted.push(file.map_err(|why| {
                let name = super::shorten(name, 200);
                format!("piece {id} cannot have the file {name}: it {why}")
            })?);
        }
        if wanted.len() > MOST_FILES {
            return Err(format!(
                "piece {id} names more than {MOST_FILES} files; name their folder instead"
            ));
        }
        Ok(wanted)
    }

    /// Whether a piece may have all of this path. If not, why.
    pub(super) fn admits(&self, path: &str) -> Result<(), &'static str> {
        if !self.allowed.iter().any(|allowed| covers(allowed, path)) {
            Err("is not in the files that this swarm may change")
        } else if self.off_limits.iter().any(|not| bars(not, path)) {
            Err("is off limits")
        } else {
            Ok(())
        }
    }

    /// The changed files that whoever has `owned` may not change.
    pub(super) fn outside(&self, owned: &[String], changed: &[String]) -> Vec<String> {
        // Only `fitting` writes a folder, and only for files that are not off limits.
        let is_barred = |file: &str| match file.ends_with('/') {
            true => self.off_limits.iter().any(|not| bars(not, file)),
            false => self.off_limits.iter().any(|not| overlap(not, file)),
        };
        let is_free =
            |file: &&String| owned.iter().any(|path| covers(path, file)) && !is_barred(file);
        let outside = changed.iter().filter(|file| !is_free(file));
        outside.cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|&path| path.into()).collect()
    }

    #[test]
    fn a_path_stays_inside_the_project_and_is_no_pattern() {
        for (text, is) in [
            ("src/a.rs", "src/a.rs"),
            (" ./src/ ", "src/"),
            ("app/[id]/page.tsx", "app/[id]/page.tsx"),
            (".gitignore", ".gitignore"),
        ] {
            assert_eq!(path(text).as_deref(), Ok(is));
        }
        let long = "a".repeat(501);
        for text in [
            "",
            "/",
            "./",
            ".",
            "/etc/passwd",
            "../a",
            "a/../b",
            "a//b",
            "src/*.rs",
            "a?",
            "a\\b",
            "a\nb",
            ".git/config",
            "sub/.GIT/hooks/",
            &long,
        ] {
            assert!(path(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn two_paths_overlap_when_one_can_hold_the_other() {
        let shares = |a, b| shared(&list(&[a]), &list(&[b])).is_some();
        for (a, b, wanted) in [
            ("src/a.rs", "src/a.rs", true),
            ("src/A.rs", "src/a.rs", true),
            ("src/", "src/a.rs", true),
            ("src/deep/", "src/", true),
            // Nobody knows yet whether this one is a file or a folder.
            ("src", "src/a.rs", true),
            ("src/a.rs", "src/a.rs.bak", false),
            ("src/", "src2/a.rs", false),
            ("src/a.rs", "src/b.rs", false),
        ] {
            assert_eq!(shares(a, b), wanted, "{a} {b}");
            assert_eq!(shares(b, a), wanted, "{b} {a}");
        }
        assert_eq!(shared(&list(&["b", "a/x"]), &list(&["a/"])).unwrap(), "a/x");
    }

    #[test]
    fn a_change_is_free_only_in_owned_files_that_are_not_off_limits() {
        let files = Files {
            allowed: list(&["src/", "Cargo.toml"]),
            off_limits: list(&["src/golden/"]),
        };
        assert_eq!(files.admits("src/a.rs"), Ok(()));
        // The rest of the folder can be worked on.
        assert_eq!(files.admits("src/"), Ok(()));
        for path in ["src/golden/a", "src/golden/", "docs/a.md", "Cargo.lock"] {
            assert!(files.admits(path).is_err(), "{path}");
        }
        let changed = list(&["src/a.rs", "src/golden/x", "src/b.rs", "Cargo.toml"]);
        let outside = |owned: &[&str]| files.outside(&list(owned), &changed);
        assert_eq!(outside(&["src/"]), ["src/golden/x", "Cargo.toml"]);
        assert_eq!(
            outside(&["src/a.rs", "Cargo.toml"]),
            ["src/golden/x", "src/b.rs"]
        );
    }
}
