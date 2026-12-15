//! A diff as files, hunks and rows. Issue 221. Styling lives elsewhere.
//!
//! One parser reads Hermes's rendered inline diff (a `<from> → <to>` line per file), a raw
//! unified diff, and `git diff` output. Hunk-header counts decide which lines are rows, so a
//! removed line whose text starts `-- ` is not mistaken for a file header.
//!
//! A removed line and the added line that replaced it are a pair ([`DiffHunk::pairs`]). For a
//! pair, [`changed_words`] names the words that differ, as byte ranges, so a renderer can mark
//! them in the text it draws.

use std::collections::HashMap;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// One parsed diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffModel {
    /// Files in the order they were opened.
    pub files: Vec<DiffFile>,
    /// Lines that are not rows of any file, such as a binary notice.
    pub notes: Vec<String>,
}

/// One file inside a diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffFile {
    /// Path before the change. Absent for a new file.
    pub old_path: Option<String>,
    /// Path after the change. Absent for a deletion.
    pub new_path: Option<String>,
    /// Hunks in order.
    pub hunks: Vec<DiffHunk>,
}

/// One hunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffHunk {
    /// The whole `@@` line.
    pub header: String,
    /// Old start line when the header parsed.
    pub old_start: Option<u32>,
    /// New start line when the header parsed.
    pub new_start: Option<u32>,
    /// Rows of this hunk.
    pub rows: Vec<DiffRow>,
}

/// One row. `text` does not include the leading sign.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffRow {
    /// Added, removed, context or a note inside the hunk.
    pub kind: RowKind,
    /// Old line number when this row has one.
    pub old_no: Option<u32>,
    /// New line number when this row has one.
    pub new_no: Option<u32>,
    /// Row text without the sign character.
    pub text: String,
}

/// What a diff row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// A line that was added.
    Added,
    /// A line that was removed.
    Removed,
    /// A line that is unchanged.
    Context,
    /// A note inside a hunk, such as "no newline".
    Note,
}

/// Counts of files and changed rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffStats {
    /// How many files the model holds.
    pub files: usize,
    /// Added rows.
    pub added: usize,
    /// Removed rows.
    pub removed: usize,
}

impl DiffModel {
    /// Added and removed rows, and the file count.
    #[must_use]
    pub fn stats(&self) -> DiffStats {
        let mut stats = DiffStats {
            files: self.files.len(),
            added: 0,
            removed: 0,
        };
        for row in self.rows() {
            match row.kind {
                RowKind::Added => stats.added += 1,
                RowKind::Removed => stats.removed += 1,
                RowKind::Context | RowKind::Note => {}
            }
        }
        stats
    }

    /// True when Hermes cut the diff before showing every row, so the counts are a floor, not a
    /// total. Hermes words the note in the user's language but always starts it with `… `.
    #[must_use]
    pub fn is_partial(&self) -> bool {
        self.notes.iter().any(|note| note.starts_with("\u{2026} "))
    }

    /// True when there is no file and no note.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.notes.is_empty()
    }

    /// The single file's new path, or its old path, without a leading `a/` or `b/`.
    #[must_use]
    pub fn display_path(&self) -> Option<&str> {
        let [file] = self.files.as_slice() else {
            return None;
        };
        file.display_path()
    }

    /// Rows, plus a header after the first hunk, plus a file row when there are several files.
    #[must_use]
    pub fn row_count(&self) -> usize {
        let rows = self.rows().count();
        let hunks: usize = self.files.iter().map(|file| file.hunks.len()).sum();
        let file_rows = if self.files.len() > 1 {
            self.files.len()
        } else {
            0
        };
        rows + hunks.saturating_sub(1) + file_rows
    }

    fn rows(&self) -> impl Iterator<Item = &DiffRow> {
        self.files
            .iter()
            .flat_map(|file| file.hunks.iter().flat_map(|hunk| hunk.rows.iter()))
    }
}

/// A line longer than this many bytes is never word-marked.
pub const WORD_MARK_MAX_BYTES: usize = 512;

/// A line with more words than this is never word-marked. Every punctuation mark is a word.
pub const WORD_MARK_MAX_WORDS: usize = 128;

/// The words that differ between a removed line and the added line that replaced it.
///
/// Each range is a run of bytes in its own line, in order, and no two ranges touch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WordChange {
    /// Changed words of the removed line.
    pub removed: Vec<Range<usize>>,
    /// Changed words of the added line.
    pub added: Vec<Range<usize>>,
}

/// The words of a line and where each starts, split at Unicode word boundaries. Runs of
/// spaces are left out, so the spacing of a line never takes part in the comparison. Stops
/// one past [`WORD_MARK_MAX_WORDS`].
fn words(line: &str) -> Vec<(usize, &str)> {
    line.split_word_bound_indices()
        .filter(|(_, piece)| !piece.chars().all(char::is_whitespace))
        .take(WORD_MARK_MAX_WORDS + 1)
        .collect()
}

/// Add `words` to `marks` as byte ranges, joined where they touch.
fn mark(words: &[(usize, &str)], marks: &mut Vec<Range<usize>>) {
    for &(start, word) in words {
        let end = start + word.len();
        match marks.last_mut() {
            Some(last) if last.end == start => last.end = end,
            _ => marks.push(start..end),
        }
    }
}

/// More than half of `words` changed.
fn mostly_changed(changed: usize, words: usize) -> bool {
    changed * 2 > words
}

/// The words that differ between `removed` and the line `added` that replaced it.
///
/// `None` when marks would not help: either line is longer than [`WORD_MARK_MAX_BYTES`] or
/// has more than [`WORD_MARK_MAX_WORDS`] words, or more than half the words of either line
/// changed, so the two are better read as whole lines. Words are split at Unicode word
/// boundaries, so punctuation marks are words of their own. Only words are compared: a change
/// in spacing is not a change, and each mark is placed where its word is in its own line.
///
/// The limits bound the work as well. A pair that cannot pass the half-the-words limit is
/// turned away by counting, before the lines are aligned.
#[must_use]
pub fn changed_words(removed: &str, added: &str) -> Option<WordChange> {
    if removed.len() > WORD_MARK_MAX_BYTES || added.len() > WORD_MARK_MAX_BYTES {
        return None;
    }
    let (old, new) = (words(removed), words(added));
    if old.len() > WORD_MARK_MAX_WORDS || new.len() > WORD_MARK_MAX_WORDS {
        return None;
    }
    // Each distinct word gets a number, so the alignment compares numbers, not text.
    let mut numbers: HashMap<&str, usize> = HashMap::new();
    // How many times each numbered word of the removed line has yet to meet a counterpart.
    let mut waiting: Vec<usize> = Vec::new();
    let old_numbers: Vec<usize> = old
        .iter()
        .map(|&(_, word)| {
            let next = numbers.len();
            let number = *numbers.entry(word).or_insert(next);
            if number == waiting.len() {
                waiting.push(0);
            }
            if let Some(count) = waiting.get_mut(number) {
                *count += 1;
            }
            number
        })
        .collect();
    let mut shared = 0;
    let new_numbers: Vec<usize> = new
        .iter()
        .map(|&(_, word)| {
            let next = numbers.len();
            let number = *numbers.entry(word).or_insert(next);
            if let Some(count) = waiting.get_mut(number).filter(|count| **count > 0) {
                *count -= 1;
                shared += 1;
            }
            number
        })
        .collect();
    // However the words are ordered, no more than `shared` of them can line up, so at least
    // the rest of each line changed.
    if mostly_changed(old.len() - shared, old.len())
        || mostly_changed(new.len() - shared, new.len())
    {
        return None;
    }
    let mut change = WordChange::default();
    let (mut old_changed, mut new_changed) = (0, 0);
    for op in similar::capture_diff_slices(similar::Algorithm::Myers, &old_numbers, &new_numbers) {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        if tag == similar::DiffTag::Equal {
            continue;
        }
        old_changed += old_range.len();
        new_changed += new_range.len();
        mark(old.get(old_range).unwrap_or_default(), &mut change.removed);
        mark(new.get(new_range).unwrap_or_default(), &mut change.added);
    }
    if mostly_changed(old_changed, old.len()) || mostly_changed(new_changed, new.len()) {
        return None;
    }
    Some(change)
}

impl DiffHunk {
    /// For each row, the row it is paired with.
    ///
    /// A run of removed rows directly followed by a run of as many added rows is a paired
    /// change: the first removed row pairs with the first added row, and so on. Runs of unequal
    /// length are not paired, because nothing says which line replaced which. A note row, such
    /// as "no newline at end of file", does not break a run.
    #[must_use]
    pub fn pairs(&self) -> Vec<Option<usize>> {
        fn close(removed: &mut Vec<usize>, added: &mut Vec<usize>, pairs: &mut [Option<usize>]) {
            if removed.len() == added.len() {
                for (&old, &new) in removed.iter().zip(added.iter()) {
                    pairs[old] = Some(new);
                    pairs[new] = Some(old);
                }
            }
            removed.clear();
            added.clear();
        }
        let mut pairs = vec![None; self.rows.len()];
        let (mut removed, mut added) = (Vec::new(), Vec::new());
        for (index, row) in self.rows.iter().enumerate() {
            match row.kind {
                RowKind::Removed => {
                    if !added.is_empty() {
                        close(&mut removed, &mut added, &mut pairs);
                    }
                    removed.push(index);
                }
                RowKind::Added => added.push(index),
                RowKind::Context => close(&mut removed, &mut added, &mut pairs),
                RowKind::Note => {}
            }
        }
        close(&mut removed, &mut added, &mut pairs);
        pairs
    }
}

impl DiffFile {
    /// The new path, or the old one, without a leading `a/` or `b/`.
    #[must_use]
    pub fn display_path(&self) -> Option<&str> {
        let path = self.new_path.as_deref().or(self.old_path.as_deref())?;
        Some(
            path.strip_prefix("a/")
                .or_else(|| path.strip_prefix("b/"))
                .unwrap_or(path),
        )
    }
}

/// File metadata lines of `git diff` that carry nothing to draw.
const METADATA: [&str; 9] = [
    "index ",
    "new file mode ",
    "deleted file mode ",
    "old mode ",
    "new mode ",
    "similarity index ",
    "dissimilarity index ",
    "copy from ",
    "copy to ",
];

/// The open hunk's remaining old and new lines, or `None` when its header did not parse.
type Remaining = Option<(u32, u32)>;

struct Parser {
    model: DiffModel,
    /// A file opened by `diff --git` that has not yet had its `---`/`+++` or a hunk.
    git_header: bool,
    /// The path of the last `--- ` line outside a hunk.
    pending_old: Option<String>,
    /// Inside a hunk: its remaining counts, and the next old and new numbers.
    hunk: Option<(Remaining, Option<u32>, Option<u32>)>,
}

/// `/dev/null` and Hermes's `a/?` and `b/?` mean the file does not exist on that side.
fn side(path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty() || matches!(path, "/dev/null" | "a/?" | "b/?") {
        None
    } else {
        Some(path.to_owned())
    }
}

/// The path of a `--- ` or `+++ ` line: cut at the first tab, trimmed.
fn header_path(rest: &str) -> Option<String> {
    side(rest.split('\t').next().unwrap_or(rest))
}

/// `@@ -a[,b] +c[,d] @@`: the starts and the counts, a missing count meaning 1.
fn hunk_numbers(line: &str) -> Option<(u32, u32, u32, u32)> {
    let rest = line.strip_prefix("@@ -")?;
    let (old, rest) = rest.split_once(" +")?;
    let end = rest.find(" @@")?;
    let new = &rest[..end];
    let range = |text: &str| -> Option<(u32, u32)> {
        let (start, count) = match text.split_once(',') {
            Some((start, count)) => (start, Some(count)),
            None => (text, None),
        };
        let digits = |value: &str| !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
        if !digits(start) || count.is_some_and(|count| !digits(count)) {
            return None;
        }
        let start = start.parse().ok()?;
        let count = match count {
            Some(count) => count.parse().ok()?,
            None => 1,
        };
        Some((start, count))
    };
    let (old_start, old_count) = range(old)?;
    let (new_start, new_count) = range(new)?;
    Some((old_start, old_count, new_start, new_count))
}

impl Parser {
    fn new() -> Self {
        Self {
            model: DiffModel {
                files: Vec::new(),
                notes: Vec::new(),
            },
            git_header: false,
            pending_old: None,
            hunk: None,
        }
    }

    fn open_file(&mut self, old_path: Option<String>, new_path: Option<String>) {
        self.model.files.push(DiffFile {
            old_path,
            new_path,
            hunks: Vec::new(),
        });
        self.git_header = false;
        self.hunk = None;
    }

    fn push_row(&mut self, kind: RowKind, text: &str) {
        let Some((remaining, old_next, new_next)) = self.hunk.as_mut() else {
            return;
        };
        let (old_no, new_no) = match kind {
            RowKind::Added => (None, *new_next),
            RowKind::Removed => (*old_next, None),
            RowKind::Context => (*old_next, *new_next),
            RowKind::Note => (None, None),
        };
        let advance = |next: &mut Option<u32>| {
            *next = next.and_then(|number| number.checked_add(1));
        };
        match kind {
            RowKind::Added => advance(new_next),
            RowKind::Removed => advance(old_next),
            RowKind::Context => {
                advance(old_next);
                advance(new_next);
            }
            RowKind::Note => {}
        }
        if let Some((old_left, new_left)) = remaining.as_mut() {
            match kind {
                RowKind::Added => *new_left -= 1,
                RowKind::Removed => *old_left -= 1,
                RowKind::Context => {
                    *old_left -= 1;
                    *new_left -= 1;
                }
                RowKind::Note => {}
            }
        }
        let row = DiffRow {
            kind,
            old_no,
            new_no,
            text: text.to_owned(),
        };
        if let Some(hunk) = self
            .model
            .files
            .last_mut()
            .and_then(|file| file.hunks.last_mut())
        {
            hunk.rows.push(row);
        }
    }

    /// Try `line` as a row of the open hunk. False closes the hunk.
    fn hunk_line(&mut self, line: &str) -> bool {
        let Some((remaining, _, _)) = self.hunk else {
            return false;
        };
        let first = line.chars().next();
        match remaining {
            Some((old_left, new_left)) if old_left > 0 || new_left > 0 => match first {
                Some('-') if old_left > 0 => self.push_row(RowKind::Removed, &line[1..]),
                Some('+') if new_left > 0 => self.push_row(RowKind::Added, &line[1..]),
                Some(' ') if old_left > 0 && new_left > 0 => {
                    self.push_row(RowKind::Context, &line[1..]);
                }
                None if old_left > 0 && new_left > 0 => self.push_row(RowKind::Context, ""),
                Some('\\') => self.push_row(RowKind::Note, &line[1..]),
                _ => return false,
            },
            Some(_) => match first {
                Some('\\') => self.push_row(RowKind::Note, &line[1..]),
                _ => return false,
            },
            None => {
                if line.starts_with("--- ") || line.starts_with("+++ ") {
                    return false;
                }
                match first {
                    Some('-') => self.push_row(RowKind::Removed, &line[1..]),
                    Some('+') => self.push_row(RowKind::Added, &line[1..]),
                    Some(' ') => self.push_row(RowKind::Context, &line[1..]),
                    Some('\\') => self.push_row(RowKind::Note, &line[1..]),
                    None => self.push_row(RowKind::Context, ""),
                    Some(_) => return false,
                }
            }
        }
        true
    }

    fn open_hunk(&mut self, line: &str) {
        if self.model.files.is_empty() {
            self.open_file(None, None);
        }
        self.git_header = false;
        let numbers = hunk_numbers(line);
        let (old_start, new_start) = match numbers {
            Some((old_start, _, new_start, _)) => (Some(old_start), Some(new_start)),
            None => (None, None),
        };
        if let Some(file) = self.model.files.last_mut() {
            file.hunks.push(DiffHunk {
                header: line.to_owned(),
                old_start,
                new_start,
                rows: Vec::new(),
            });
        }
        self.hunk = Some((
            numbers.map(|(_, old_count, _, new_count)| (old_count, new_count)),
            old_start,
            new_start,
        ));
    }

    fn outside_line(&mut self, line: &str) {
        // Hermes's localised header line: dropped by its marker, never by its words.
        if self.model.files.is_empty() && line.trim_start().starts_with('\u{250a}') {
            return;
        }
        if line.starts_with("@@") {
            self.open_hunk(line);
        } else if let Some(rest) = line.strip_prefix("diff --git ") {
            let (old_path, new_path) = match rest.rfind(" b/") {
                Some(split) => (side(&rest[..split]), side(&rest[split + 1..])),
                None => (None, None),
            };
            self.open_file(old_path, new_path);
            self.git_header = true;
        } else if METADATA.iter().any(|prefix| line.starts_with(prefix)) {
        } else if let Some(rest) = line.strip_prefix("rename from ") {
            if let Some(file) = self.model.files.last_mut() {
                file.old_path = side(rest);
            }
        } else if let Some(rest) = line.strip_prefix("rename to ") {
            if let Some(file) = self.model.files.last_mut() {
                file.new_path = side(rest);
            }
        } else if let Some(rest) = line.strip_prefix("--- ") {
            self.pending_old = header_path(rest);
        } else if let Some(rest) = line.strip_prefix("+++ ") {
            let old_path = self.pending_old.take();
            let new_path = header_path(rest);
            if self.git_header {
                if let Some(file) = self.model.files.last_mut() {
                    file.old_path = old_path;
                    file.new_path = new_path;
                }
                self.git_header = false;
            } else {
                self.open_file(old_path, new_path);
            }
        } else if let Some((old, new)) = line.split_once(" \u{2192} ") {
            self.open_file(side(old), side(new));
        } else if !line.trim().is_empty() {
            self.model.notes.push(line.to_owned());
        }
    }

    fn line(&mut self, line: &str) {
        if self.hunk.is_some() {
            if self.hunk_line(line) {
                return;
            }
            self.hunk = None;
        }
        self.outside_line(line);
    }
}

/// Read a Hermes diff, a unified diff, or `git diff` text. Never panics.
///
/// The text has its escape sequences removed already. Issue 221.
#[must_use]
pub fn parse_diff(text: &str) -> DiffModel {
    let mut parser = Parser::new();
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last().is_some_and(|last| last.is_empty()) {
        lines.pop();
    }
    for line in lines {
        parser.line(line.strip_suffix('\r').unwrap_or(line));
    }
    parser.model
}
