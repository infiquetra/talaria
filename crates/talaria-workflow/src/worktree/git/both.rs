//! Text that two sides of a merge added at the same place of a file.
//!
//! Git stops there, because nobody told it which text comes first. For two entries of a changelog
//! that does not matter, and refusing the work of an agent for it helps nobody. So both texts stay,
//! each of them whole. In a program the order can matter, and there they only stay when somebody
//! runs a check on the result. Anything else that Git cannot merge stays a conflict: a line that a
//! side changed or removed, and a file that both made.

use super::{
    join::look,
    manage::os_path,
    merge::{FEW, JoinFolder, Unchanged},
    *,
};
use std::collections::HashSet;

/// The kinds of files that people read. Those that are also read by a program are not here, such as
/// `.txt` for `requirements.txt` and `.mdx` for the code it can have.
const DOCUMENTS: [&str; 6] = ["md", "markdown", "rst", "adoc", "asciidoc", "org"];

/// More of one character in a row than this is no text that somebody wrote.
const LONGEST_RUN: usize = 1000;
/// Each file takes Git a few commands. Two who meet in more files than this did not just add
/// something to each.
const MOST_FILES: usize = 200;

/// Where both texts may stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Both {
    InDocuments,
    /// Also in programs and all other text.
    Everywhere,
}

/// A file as Git has it when it cannot merge it: at the common commit, on the side that is there,
/// and on the one that comes in.
#[derive(Default)]
struct Sides([Option<Side>; 3]);

struct Side {
    mode: String,
    blob: String,
}

impl JoinFolder {
    /// Merge `tip` into `from` where Git has stopped, with both texts in each file where they may
    /// stay and the two only added some at the same place. The answer is the merge commit, or the
    /// files that stand in the way of it, and then nothing has changed.
    pub(super) fn with_both(
        &self,
        from: &str,
        tip: &str,
        message: &str,
        may_stay: Both,
    ) -> Result<Result<String, Vec<Vec<u8>>>, Unchanged> {
        let files = self.stopped_at()?;
        if files.len() > MOST_FILES {
            return Ok(Err(files.into_keys().collect()));
        }
        let as_text = self.merged_as_text(&files, may_stay)?;
        let scratch = {
            self.look()?;
            // Below the folder of the join, which is cleaned after a kill as well.
            let made = tempfile::tempdir_in(&self.folder);
            made.map_err(|e| format!("cannot use {}: {e}", self.folder.display()))?
        };
        let mut settled = Vec::new();
        let mut in_the_way = Vec::new();
        for (name, sides) in files {
            let merged = match as_text.contains(&name) {
                true => self.both(&sides, scratch.path())?,
                false => None,
            };
            match merged {
                Some((mode, text)) => settled.push((name, mode, text)),
                None => in_the_way.push(name),
            }
        }
        if !in_the_way.is_empty() {
            return Ok(Err(in_the_way));
        }
        let made = |args: &[&OsStr]| -> Result<String, Unchanged> {
            let output = success(self.change_here(args)?)?;
            Ok(String::from_utf8_lossy(&output).trim().to_owned())
        };
        let merged = scratch.path().join("merged");
        for (name, mode, text) in settled {
            fs::write(&merged, text)
                .map_err(|e| format!("cannot write {}: {e}", merged.display()))?;
            // As it is, without what the attributes of the file make of a file that is checked out.
            let write = ["hash-object", "-w", "--no-filters", "--"].map(OsStr::new);
            let blob = made(&[&write[..], &[merged.as_os_str()]].concat())?;
            let mut entry = OsString::from(format!("{mode},{blob},"));
            entry.push(os_path(&name));
            made(&["update-index".as_ref(), "--cacheinfo".as_ref(), &entry])?;
        }
        let tree = made(&["write-tree".as_ref()])?;
        let commit = ["commit-tree", &tree, "-p", from, "-p", tip, "-m", message];
        let commit = made(&commit.map(OsStr::new))?;
        drop(scratch);
        self.back_to(&commit)?;
        Ok(Ok(commit))
    }

    /// The files Git could not merge.
    fn stopped_at(&self) -> Result<BTreeMap<Vec<u8>, Sides>, String> {
        let list = success(look(&self.folder, &["ls-files", "-z", "--unmerged"])?)?;
        let mut files = BTreeMap::<Vec<u8>, Sides>::new();
        for entry in list.split(|&b| b == 0).filter(|entry| !entry.is_empty()) {
            let strange = || {
                let entry = String::from_utf8_lossy(entry);
                format!("git lists a file it cannot merge in a new way: {entry}")
            };
            let tab = entry.iter().position(|&b| b == b'\t').ok_or_else(strange)?;
            let about = String::from_utf8_lossy(&entry[..tab]).into_owned();
            let about: Vec<&str> = about.split(' ').collect();
            let [mode, blob, stage @ ("1" | "2" | "3")] = about[..] else {
                return Err(strange());
            };
            let side = Side {
                mode: mode.to_owned(),
                blob: blob.to_owned(),
            };
            let stage = usize::from(stage.as_bytes()[0] - b'1');
            let sides = files.entry(entry[tab + 1..].to_vec()).or_default();
            sides.0[stage] = Some(side);
        }
        Ok(files)
    }

    /// Those of `files` where both texts may stay, and that nobody has told Git to merge in another
    /// way, or not at all.
    fn merged_as_text(
        &self,
        files: &BTreeMap<Vec<u8>, Sides>,
        may_stay: Both,
    ) -> Result<HashSet<Vec<u8>>, String> {
        let mut text = HashSet::new();
        let may = files
            .keys()
            .filter(|name| may_stay == Both::Everywhere || is_document(name));
        let files: Vec<OsString> = may.map(|name| os_path(name).into()).collect();
        // Some at a time: Git answers while it still reads, and a command line has its limits.
        for some in files.chunks(FEW) {
            let ask = ["check-attr", "-z", "merge", "--"].map(OsStr::new);
            let some: Vec<&OsStr> = some.iter().map(OsString::as_os_str).collect();
            let told = success(run(&self.folder, &[&ask[..], &some].concat())?)?;
            let told: Vec<&[u8]> = told.split(|&b| b == 0).collect();
            let (told, _) = told.as_chunks::<3>();
            let as_text = told
                .iter()
                .filter(|[_, _, how]| [&b"unspecified"[..], b"set", b"text"].contains(how));
            text.extend(as_text.map(|[name, ..]| name.to_vec()));
        }
        Ok(text)
    }

    /// The mode and the text of a file with what both sides added, or `None` when they did more
    /// than that.
    fn both(&self, sides: &Sides, scratch: &Path) -> Result<Option<(String, Vec<u8>)>, Unchanged> {
        let [Some(base), Some(ours), Some(theirs)] = &sides.0 else {
            return Ok(None);
        };
        let modes = [&base.mode, &ours.mode, &theirs.mode];
        if modes.iter().any(|mode| *mode != modes[0]) || !modes[0].starts_with("100") {
            return Ok(None);
        }
        let mut longest = 0;
        let mut files = Vec::new();
        for (name, side) in [("ours", ours), ("base", base), ("theirs", theirs)] {
            let text = success(look(&self.folder, &["cat-file", "blob", &side.blob])?)?;
            longest = longest.max(longest_run(&text));
            let file = scratch.join(name);
            fs::write(&file, text).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
            files.push(file);
        }
        if longest > LONGEST_RUN {
            return Ok(None);
        }
        // Longer than anything like it in the text, so that no line of it passes for a mark.
        let marks = longest.max(6) + 1;
        let size = format!("--marker-size={marks}");
        // With the text that was there before, a block is all that a side has at that place. Without
        // it, Git takes lines out of the two blocks that are the same.
        let args = ["merge-file", "-p", "-q", "--diff3", &size].map(OsStr::new);
        let files: Vec<&OsStr> = files.iter().map(|file| file.as_os_str()).collect();
        let output = run(&self.folder, &[&args[..], &files].concat())?;
        // It is the number of conflicts. More than this is an error, as for a file that is no text.
        if !matches!(output.status.code(), Some(0..=127)) {
            return Ok(None);
        }
        Ok(joined(&output.stdout, marks).map(|text| (base.mode.clone(), text)))
    }
}

/// Whether people read this file and no program does.
pub(crate) fn is_document(name: &[u8]) -> bool {
    let name = String::from_utf8_lossy(name);
    let kind = Path::new(&*name).extension().and_then(OsStr::to_str);
    kind.is_some_and(|kind| DOCUMENTS.iter().any(|one| kind.eq_ignore_ascii_case(one)))
}

/// The length of the longest row of one of the characters that Git's marks are made of.
fn longest_run(text: &[u8]) -> usize {
    let rows = text.chunk_by(|a, b| a == b);
    let rows = rows.filter(|row| b"<|=>".contains(&row[0]));
    rows.map(<[u8]>::len).max().unwrap_or_default()
}

/// The text of a merge with both blocks at each place where it stopped, the one that was there
/// first. `None` when there was something at such a place before. `marks` is how long Git's marks are.
fn joined(merged: &[u8], marks: usize) -> Option<Vec<u8>> {
    let is_mark =
        |line: &[u8], of: u8| line.len() >= marks && line[..marks].iter().all(|&b| b == of);
    let mut text = Vec::with_capacity(merged.len());
    let mut before = false;
    for line in merged.split_inclusive(|&b| b == b'\n') {
        if is_mark(line, b'|') {
            before = true;
        } else if is_mark(line, b'=') {
            before = false;
        } else if before {
            return None;
        } else if !is_mark(line, b'<') && !is_mark(line, b'>') {
            text.extend_from_slice(line);
        }
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_are_what_people_read() {
        for name in ["CHANGELOG.md", "docs/Log.MD", "a.b/notes.rst", "x.org"] {
            assert!(is_document(name.as_bytes()), "{name}");
        }
        for name in [
            "main.rs",
            "requirements.txt",
            "page.mdx",
            "md",
            ".md",
            "a.md/b",
        ] {
            assert!(!is_document(name.as_bytes()), "{name}");
        }
    }

    #[test]
    fn a_text_with_something_there_before_is_not_joined() {
        let marks = |base: &str| format!("a\n<<<< x\none\n|||| y\n{base}====\ntwo\n>>>> z\nb\n");
        let both = joined(marks("").as_bytes(), 4);
        assert_eq!(both.as_deref(), Some(&b"a\none\ntwo\nb\n"[..]));
        assert_eq!(joined(marks("old\n").as_bytes(), 4), None);
        assert_eq!(joined(marks("\n").as_bytes(), 4), None);
        // The marks are longer than any row like them in the text.
        assert_eq!(longest_run(b"a == b\n=====\n<<<\n||||||"), 6);
        assert_eq!(longest_run(b"nothing"), 0);
    }
}
