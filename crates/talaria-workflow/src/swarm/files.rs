//! Which files a swarm may change, and who has them. A path is a file inside the project, or a
//! folder with everything in it if it ends in `/`. There are no patterns: whether two of them mean
//! the same file can depend on files that do not exist yet.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::state::{Piece, PieceOutcome, PieceResult};

/// What a charter says about files. Without it a swarm only investigates.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Files {
    pub allowed: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub off_limits: Vec<String>,
}

/// The files in a folder that differ from what it started with.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Changed {
    pub files: Vec<String>,
    /// Those that differ from what the turn's piece found there, if others worked there before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<Vec<String>>,
    /// Those that are not committed as they are. A join takes only the commit that is checked out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<String>,
    /// The branches with other commits than that one, and where they are.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub elsewhere: BTreeMap<String, String>,
    /// What is there now, for whoever goes on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<Stand>,
    /// Why there can be more than these.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unknown: Option<String>,
    /// The folder is not there any more, so nobody can go on in it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
}

/// What there is in a folder at some moment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stand {
    /// The commit that is checked out.
    pub head: String,
    /// The commit with everything, also what was not committed.
    pub all: String,
}

/// The folder of a turn that may change files. It belongs to the piece and not to the turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Home {
    /// The call that it was made for, if that was an earlier one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    /// What the piece found there when it began, if others had worked there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<Stand>,
    /// Its files, and then those of the finished work there.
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
fn covers(path: &str, other: &str) -> bool {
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

/// Where a piece with files can start.
pub(super) enum Place {
    /// In this folder, or in a new one.
    In(Option<String>),
    /// Another piece works on the same files or in the same folder.
    Later,
    /// The files are in the work of these, each in a folder of its own.
    Apart(String),
}

impl Piece {
    /// It has begun, and nobody else may touch its files: also while it waits for another try.
    fn works(&self) -> bool {
        self.home.is_some() && self.result.is_none()
    }

    /// The folder with its work, if there is any to go on with.
    fn left_work(&self) -> Option<&String> {
        let keeps = |result: &PieceResult| result.keeps;
        self.home
            .as_ref()
            .filter(|_| self.result.as_ref().is_some_and(keeps))
    }

    fn is_free(&self) -> bool {
        self.result.is_some() && self.left_work().is_none()
    }
}

/// The pieces whose finished work is in this folder.
pub(super) fn worked_in<'a>(pieces: &'a [Piece], home: &'a str) -> impl Iterator<Item = &'a Piece> {
    let is_there = move |piece: &&Piece| piece.left_work().is_some_and(|theirs| theirs == home);
    pieces.iter().filter(is_there)
}

/// The files among `changed` that are finished work of others in the folder of this piece, and that it
/// may not change. Anything else that it put back to how it was at the start is no change.
pub(super) fn theirs(pieces: &[Piece], index: usize, changed: &[String]) -> Vec<String> {
    let piece = &pieces[index];
    let others = || (piece.home.iter()).flat_map(|home| worked_in(pieces, home));
    let is_theirs =
        |file: &&String| !has(&piece.files, file) && others().any(|other| has(&other.files, file));
    changed.iter().filter(is_theirs).cloned().collect()
}

/// The files in the folder of this piece that nobody who is done stands for after this turn of it. If
/// nobody can tell what it changed there, these are all that anybody worked on.
pub(super) fn doubted(
    pieces: &[Piece],
    index: usize,
    changed: &Changed,
    is_done: bool,
) -> Option<Vec<String>> {
    let piece = &pieces[index];
    let mut others = (piece.home.iter()).flat_map(|home| worked_in(pieces, home));
    let is_first = others.next().is_none();
    let since = match (&changed.since, is_first) {
        _ if changed.unknown.is_some() => return None,
        (Some(since), _) => since,
        (None, true) => &changed.files,
        (None, false) => return None,
    };
    let is_doubted = |file: &&String| match has(&piece.files, file) {
        true => !is_done,
        false => is_still_work(pieces, index, changed, file),
    };
    Some(since.iter().filter(is_doubted).cloned().collect())
}

/// Whether this file differs from the start, or is one that somebody worked on in the folder of
/// this piece. Any other one is as if nobody had ever touched it.
pub(super) fn is_still_work(pieces: &[Piece], index: usize, changed: &Changed, file: &str) -> bool {
    changed.files.iter().any(|other| overlap(other, file)) || has(&all_there(pieces, index), file)
}

pub(super) fn has(files: &[String], file: &str) -> bool {
    files.iter().any(|path| covers(path, file))
}

/// All files that anybody has in the folder of this piece.
pub(super) fn all_there(pieces: &[Piece], index: usize) -> Vec<String> {
    let piece = &pieces[index];
    let others = (piece.home.iter()).flat_map(|home| worked_in(pieces, home));
    let others = others.filter(|other| other.id != piece.id);
    let files = others.flat_map(|other| &other.files);
    files.chain(&piece.files).cloned().collect()
}

/// A piece with these `files` is done, and stands for them as they are, except for those that it
/// `left` without a commit.
pub(super) fn settle(in_doubt: &mut BTreeSet<String>, files: &[String], left: &[String]) {
    let is_left = |file: &String| left.iter().any(|other| overlap(other, file));
    in_doubt.retain(|file| !has(files, file) || is_left(file));
}

/// Name the files that differ in place of a folder that nobody with work there has. Nobody may be
/// able to have all of it any more.
pub(super) fn narrow(in_doubt: &mut BTreeSet<String>, there: &[String], changed: &[String]) {
    let is_wide = |path: &String| path.ends_with('/') && !has(there, path);
    let wide: Vec<String> = in_doubt
        .iter()
        .filter(|path| is_wide(path))
        .cloned()
        .collect();
    in_doubt.retain(|path| !is_wide(path));
    in_doubt.extend(changed.iter().filter(|file| has(&wide, file)).cloned());
}

pub(super) fn place(pieces: &[Piece], index: usize) -> Place {
    let piece = &pieces[index];
    if piece.home.is_some() {
        return Place::In(piece.home.clone());
    }
    let shares = |other: &&Piece| shared(&piece.files, &other.files).is_some();
    let left: Vec<_> = (pieces.iter().filter(shares))
        .filter_map(|other| Some((other.left_work()?, &other.id)))
        .collect();
    let home = left.first().map(|(home, _)| *home);
    if left.iter().any(|(other, _)| Some(*other) != home) {
        let ids: Vec<&str> = left.iter().map(|(_, id)| id.as_str()).collect();
        return Place::Apart(ids.join(" and "));
    }
    let is_there = |other: &Piece| home.is_some() && other.home.as_ref() == home;
    // One that was handed out before and still waits goes first. If this one began in another folder,
    // nobody could have the files of both.
    let mut before = pieces[..index]
        .iter()
        .filter(|other| other.result.is_none());
    let mut others = pieces.iter().filter(|other| other.works());
    match before.any(|other| shares(&other))
        || others.any(|other| shares(&other) || is_there(other))
    {
        true => Place::Later,
        false => Place::In(home.cloned()),
    }
}

/// Why nobody can work on the files of these at once.
pub(super) fn apart(piece: &str, file: &str, ids: &str) -> String {
    format!(
        "piece {piece} needs {file}, and its files are also those of {ids}. Each works in a folder of its own, and their work is not joined yet, so nobody can go on with both. Hand out a piece with the files of only one of them, or leave this open and say so in the answer"
    )
}

/// The first of the pieces that a new one goes on after, because they share files: its place among
/// `pieces`. The error says that there are several.
pub(super) fn line<'a>(
    id: &str,
    files: &[String],
    pieces: impl Iterator<Item = &'a Piece>,
) -> Result<Option<usize>, String> {
    let shares = |other: &&Piece| !other.is_free() && shared(files, &other.files).is_some();
    let others: Vec<&Piece> = pieces.filter(shares).collect();
    let line = others.first().map(|other| other.line);
    if others.iter().any(|other| Some(other.line) != line) {
        let ids: Vec<&str> = others.iter().map(|other| other.id.as_str()).collect();
        let file = others.last().and_then(|other| shared(files, &other.files));
        let file = file.map_or("", String::as_str);
        return Err(apart(id, file, &ids.join(" and ")));
    }
    Ok(line)
}

impl Files {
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

    /// What became of the files of a piece that ended.
    pub(super) fn judge(
        &self,
        pieces: &[Piece],
        index: usize,
        changed: Option<Changed>,
        result: &mut PieceResult,
    ) {
        let piece = &pieces[index];
        let Some(home) = &piece.home else { return };
        let changed = changed.unwrap_or_else(|| Changed::unknown("nobody looked".into()));
        let is_done = matches!(
            result.outcome,
            PieceOutcome::Completed | PieceOutcome::CutShort
        );
        let mut owned = piece.files.clone();
        owned.extend(worked_in(pieces, home).flat_map(|other| other.files.clone()));
        result.keeps = is_done && (changed.unknown.is_some() || !changed.files.is_empty());
        result.outside = self.outside(&owned, &changed.files);
        // What it changed of the finished work before it that it was not given.
        let mut others = theirs(pieces, index, &changed.since.unwrap_or_default());
        // What was in doubt before may be as somebody else left it.
        let is_new = |file: &String| piece.doubted.iter().any(|path| covers(path, file));
        others.retain(|file| is_new(file) && !result.outside.contains(file));
        result.outside.extend(others);
        let has_others = worked_in(pieces, home).next().is_some();
        if has_others && piece.found.is_none() {
            let why = "nobody knows what the ones before it had left there";
            result.unknown = Some(why.into());
        }
        result.unknown = changed.unknown.or(result.unknown.take());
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
