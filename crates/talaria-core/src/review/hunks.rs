//! One file's changes as Git keeps them: the hunks between `HEAD` and the index, and the hunks
//! between the index and the file. Pure, and on bytes: a text that is not UTF-8 stays as it is.

use std::ops::Range;
use std::sync::Arc;

use crate::diff::{DiffHunk, DiffRow, RowKind};
use crate::review::model::{ChangedFile, FileStatus};
use crate::review::ship::{ShipRefusal, in_worktrees, refusal_text};

/// Which of the two diffs a hunk belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum HunkSide {
    /// Between `HEAD` and the index.
    Staged,
    /// Between the index and the file.
    Unstaged,
}

/// One line of a hunk, with its line end. The last line of a file can have none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HunkLine {
    /// Added, removed or unchanged. Never a note.
    pub kind: RowKind,
    /// The bytes without the sign.
    pub bytes: Vec<u8>,
}

/// One hunk with its place on both sides, as the `@@` line gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub old_count: u32,
    pub new_start: u32,
    pub new_count: u32,
    /// What Git prints behind the second `@@`.
    pub section: Vec<u8>,
    pub lines: Vec<HunkLine>,
}

/// One of the two diffs of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideDiff {
    /// The whole object name of the old content.
    pub old_oid: String,
    /// The whole object name of the new content, as Git would store it.
    pub new_oid: String,
    pub hunks: Vec<Hunk>,
}

/// Both diffs of a file, exactly as they were read. Two equal values mean that neither the
/// index nor the file has changed in anything that Git sees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHunks {
    pub path: String,
    /// `100644` or `100755`.
    pub mode: String,
    pub staged: Option<SideDiff>,
    pub unstaged: Option<SideDiff>,
}

/// What one key does with one hunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HunkOp {
    Stage,
    Unstage,
    Discard,
}

/// One hunk to change, and everything the person saw when they chose it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HunkChange {
    pub op: HunkOp,
    /// The file as it was read for the screen.
    pub seen: Arc<FileHunks>,
    /// Which hunk of the side that `op` works on.
    pub index: usize,
}

/// Why a file is staged or discarded as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WholeOnly {
    New,
    Deleted,
    Renamed,
    Conflicted,
    Binary,
    Mode,
    Submodule,
    Link,
    Type,
    Worktrees,
    TooLong,
    TooLarge,
    Name,
    /// The hunks do not give the bytes that Git has.
    Unsure,
}

impl WholeOnly {
    /// The sentence for the screen.
    #[must_use]
    pub fn text(self) -> String {
        let why = match self {
            Self::New => "This file is new",
            Self::Deleted => "This file was deleted",
            Self::Renamed => "This file was renamed or copied",
            Self::Conflicted => {
                return "This file has a conflict: resolve it first, then stage the whole file."
                    .to_owned();
            }
            Self::Binary => "This file is binary",
            Self::Mode => "The mode of this file changed",
            Self::Submodule => "This is a submodule",
            Self::Link => "This is a symbolic link",
            Self::Type => "The type of this file changed",
            Self::Worktrees => return refusal_text(&ShipRefusal::WorktreesFolder),
            Self::TooLong => "This diff is cut for its length",
            Self::TooLarge => "This file is too large",
            Self::Name => "The name of this file is not UTF-8",
            Self::Unsure => "Talaria cannot be sure of the bytes of this diff",
        };
        format!("{why}: stage or discard it as a whole, in the list.")
    }

    /// The reason that a row of the listing gives by itself.
    #[must_use]
    pub fn of(file: &ChangedFile) -> Option<Self> {
        if in_worktrees(&file.path) {
            return Some(Self::Worktrees);
        }
        if file.path.contains('\u{fffd}') {
            return Some(Self::Name);
        }
        match file.status {
            FileStatus::Modified => None,
            FileStatus::Added | FileStatus::Untracked => Some(Self::New),
            FileStatus::Deleted => Some(Self::Deleted),
            FileStatus::Renamed | FileStatus::Copied => Some(Self::Renamed),
            FileStatus::TypeChanged => Some(Self::Type),
            FileStatus::Conflicted => Some(Self::Conflicted),
        }
    }
}

/// The diff of a file with uncommitted changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileDiff {
    /// One hunk of it can be staged, unstaged or discarded.
    Hunks(Arc<FileHunks>),
    /// Only the whole file can.
    Whole {
        why: WholeOnly,
        /// The diff as Git prints it, or a sentence in its place.
        text: String,
    },
}

/// Read the output of `git diff --full-index` for one path. `None` when there is no change.
///
/// Anything that is not one plain text change of one regular file is a reason to work on the
/// whole file.
pub fn parse_side(raw: &[u8]) -> Result<Option<(String, SideDiff)>, WholeOnly> {
    if raw.is_empty() {
        return Ok(None);
    }
    let mut lines = Lines(raw);
    let first = lines.next().unwrap_or_default();
    if !first.starts_with(b"diff --git ") {
        // `* Unmerged path` is a conflict; anything else is not a diff that Talaria asked for.
        return Err(
            if first.starts_with(b"* Unmerged") || first.starts_with(b"diff --cc") {
                WholeOnly::Conflicted
            } else {
                WholeOnly::Unsure
            },
        );
    }
    let mut index = None;
    let mut hunks = Vec::new();
    while let Some(line) = lines.next() {
        let text = String::from_utf8_lossy(line);
        let text = text.trim_end_matches('\n');
        if text.starts_with("@@ ") {
            hunks.push(read_hunk(line, &mut lines).ok_or(WholeOnly::Unsure)?);
            continue;
        }
        if !hunks.is_empty() {
            // A second file: a changed type is a deletion and a creation.
            return Err(WholeOnly::Type);
        }
        if let Some(rest) = text.strip_prefix("index ") {
            let (names, mode) = rest.split_once(' ').unwrap_or((rest, ""));
            let (old, new) = names.split_once("..").ok_or(WholeOnly::Unsure)?;
            index = Some((old.to_owned(), new.to_owned(), mode.to_owned()));
        } else if text.starts_with("new file mode ") {
            return Err(WholeOnly::New);
        } else if text.starts_with("deleted file mode ") {
            return Err(WholeOnly::Deleted);
        } else if text.starts_with("old mode ") || text.starts_with("new mode ") {
            return Err(WholeOnly::Mode);
        } else if text.starts_with("Binary files ") || text.starts_with("GIT binary patch") {
            return Err(WholeOnly::Binary);
        } else if !(text.starts_with("--- ") || text.starts_with("+++ ")) {
            return Err(WholeOnly::Unsure);
        }
    }
    let (old_oid, new_oid, mode) = index.ok_or(WholeOnly::Unsure)?;
    match mode.as_str() {
        "100644" | "100755" => {}
        "160000" => return Err(WholeOnly::Submodule),
        "120000" => return Err(WholeOnly::Link),
        _ => return Err(WholeOnly::Unsure),
    }
    if hunks.is_empty() || !is_oid(&old_oid) || !is_oid(&new_oid) {
        return Err(WholeOnly::Unsure);
    }
    Ok(Some((
        mode,
        SideDiff {
            old_oid,
            new_oid,
            hunks,
        },
    )))
}

fn is_oid(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The lines of a text with their line ends.
struct Lines<'a>(&'a [u8]);

impl<'a> Iterator for Lines<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        if self.0.is_empty() {
            return None;
        }
        let end = self.0.iter().position(|byte| *byte == b'\n');
        let (line, rest) = self.0.split_at(end.map_or(self.0.len(), |end| end + 1));
        self.0 = rest;
        Some(line)
    }
}

/// `-12,3` or `-12`, without the sign.
fn read_range(text: &str) -> Option<(u32, u32)> {
    match text.split_once(',') {
        Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
        None => Some((text.parse().ok()?, 1)),
    }
}

/// One hunk: the counts of the header decide where it ends, not the look of a line.
fn read_hunk(header: &[u8], lines: &mut Lines<'_>) -> Option<Hunk> {
    let rest = header.strip_prefix(b"@@ -")?;
    let end = rest.windows(3).position(|bytes| bytes == b" @@")?;
    let ranges = std::str::from_utf8(rest.get(..end)?).ok()?;
    let (old, new) = ranges.split_once(" +")?;
    let ((old_start, old_count), (new_start, new_count)) = (read_range(old)?, read_range(new)?);
    let section = rest.get(end + 3..)?;
    let section = section.strip_suffix(b"\n").unwrap_or(section);
    let section = section.strip_prefix(b" ").unwrap_or(section).to_vec();
    let (mut old_left, mut new_left) = (old_count, new_count);
    let mut read: Vec<HunkLine> = Vec::new();
    loop {
        // `\ No newline at end of file`, in the language of the person, belongs to the line
        // before it.
        if lines.0.first() == Some(&b'\\') {
            lines.next();
            let last = read.last_mut()?;
            if last.bytes.pop() != Some(b'\n') {
                return None;
            }
            continue;
        }
        if old_left == 0 && new_left == 0 {
            break;
        }
        let line = lines.next()?;
        // With `diff.suppressBlankEmpty` an empty unchanged line has no sign.
        let (kind, bytes) = match line.first()? {
            b' ' => (RowKind::Context, line.get(1..)?),
            b'-' => (RowKind::Removed, line.get(1..)?),
            b'+' => (RowKind::Added, line.get(1..)?),
            b'\n' => (RowKind::Context, line),
            _ => return None,
        };
        if kind != RowKind::Added {
            old_left = old_left.checked_sub(1)?;
        }
        if kind != RowKind::Removed {
            new_left = new_left.checked_sub(1)?;
        }
        read.push(HunkLine {
            kind,
            bytes: bytes.to_vec(),
        });
    }
    read.iter()
        .any(|line| line.kind != RowKind::Context)
        .then_some(Hunk {
            old_start,
            old_count,
            new_start,
            new_count,
            section,
            lines: read,
        })
}

/// The bytes of `text` from its line `start` on, where a hunk with no lines on that side
/// stands behind line `start`.
fn offset_of(text: &[u8], start: u32, count: u32) -> Option<usize> {
    let before = if count == 0 {
        start
    } else {
        start.checked_sub(1)?
    };
    let mut lines = Lines(text);
    for _ in 0..before {
        lines.next()?.ends_with(b"\n").then_some(())?;
    }
    Some(text.len() - lines.0.len())
}

impl Hunk {
    /// The lines that this hunk has before the change, or after it.
    fn bytes(&self, without: RowKind) -> Vec<u8> {
        self.lines
            .iter()
            .filter(|line| line.kind != without)
            .flat_map(|line| line.bytes.iter().copied())
            .collect()
    }

    /// `text`, which is the old content, with this hunk alone. `None` when the lines at exactly
    /// that place are not the ones of the hunk: nothing is searched for.
    #[must_use]
    pub fn forward(&self, text: &[u8]) -> Option<Vec<u8>> {
        splice(
            text,
            (self.old_start, self.old_count),
            &self.bytes(RowKind::Added),
            &self.bytes(RowKind::Removed),
        )
        .map(|(text, _)| text)
    }

    /// `text`, which is the new content, without this hunk. The number is the first byte that
    /// can differ.
    #[must_use]
    pub fn backward(&self, text: &[u8]) -> Option<(Vec<u8>, usize)> {
        splice(
            text,
            (self.new_start, self.new_count),
            &self.bytes(RowKind::Removed),
            &self.bytes(RowKind::Added),
        )
    }

    /// Added and removed lines.
    #[must_use]
    pub fn counts(&self) -> (usize, usize) {
        let of = |kind| self.lines.iter().filter(|line| line.kind == kind).count();
        (of(RowKind::Added), of(RowKind::Removed))
    }

    /// The first and the last line that this hunk changes, as lines of the new content. For
    /// lines that only went away the first is one more than the last.
    #[must_use]
    pub fn changed_lines(&self) -> (u32, u32) {
        let mut next = if self.new_count == 0 {
            self.new_start + 1
        } else {
            self.new_start
        };
        let (mut first, mut last) = (u32::MAX, 0);
        for line in &self.lines {
            match line.kind {
                RowKind::Added => {
                    (first, last) = (first.min(next), last.max(next));
                    next += 1;
                }
                RowKind::Removed => {
                    (first, last) = (first.min(next), last.max(next.saturating_sub(1)));
                }
                RowKind::Context | RowKind::Note => next += 1,
            }
        }
        (first, last)
    }

    /// Where the change is: `line 12`, `lines 12–15`, or `after line 11` for lines that are gone.
    #[must_use]
    pub fn place(&self) -> String {
        let (first, last) = self.changed_lines();
        if first > last {
            return if last == 0 {
                "at the top".to_owned()
            } else {
                format!("after line {last}")
            };
        }
        if first == last {
            format!("line {first}")
        } else {
            format!("lines {first}\u{2013}{last}")
        }
    }

    /// The change in words that fit behind "staged" and "discard".
    #[must_use]
    pub fn what(&self) -> String {
        match self.counts() {
            (0, 1) => format!("the deletion of 1 line {}", self.place()),
            (0, gone) => format!("the deletion of {gone} lines {}", self.place()),
            _ => self.place(),
        }
    }

    /// The hunk for the eye: bytes that are not UTF-8 are shown as replacement characters.
    #[must_use]
    pub fn shown(&self) -> DiffHunk {
        let (mut old, mut new) = (self.old_start, self.new_start);
        let mut rows = Vec::with_capacity(self.lines.len());
        for line in &self.lines {
            let has_end = line.bytes.ends_with(b"\n");
            let text = line.bytes.strip_suffix(b"\n").unwrap_or(&line.bytes);
            let (mut old_no, mut new_no) = (None, None);
            if line.kind != RowKind::Added {
                old_no = Some(old);
                old += 1;
            }
            if line.kind != RowKind::Removed {
                new_no = Some(new);
                new += 1;
            }
            rows.push(DiffRow {
                kind: line.kind,
                old_no,
                new_no,
                text: String::from_utf8_lossy(text).into_owned(),
            });
            if !has_end {
                rows.push(DiffRow {
                    kind: RowKind::Note,
                    old_no: None,
                    new_no: None,
                    text: "\\ No newline at end of file".to_owned(),
                });
            }
        }
        DiffHunk {
            header: format!(
                "@@ -{},{} +{},{} @@ {}",
                self.old_start,
                self.old_count,
                self.new_start,
                self.new_count,
                String::from_utf8_lossy(&self.section)
            )
            .trim_end()
            .to_owned(),
            old_start: Some(self.old_start),
            new_start: Some(self.new_start),
            rows,
        }
    }
}

fn splice(text: &[u8], range: (u32, u32), gone: &[u8], come: &[u8]) -> Option<(Vec<u8>, usize)> {
    let start = offset_of(text, range.0, range.1)?;
    let rest = text.get(start..)?.strip_prefix(gone)?;
    // The hunk ends with a line of its own on both sides, or at the end of the text.
    let whole = |piece: &[u8]| piece.is_empty() || piece.ends_with(b"\n") || rest.is_empty();
    if !whole(gone) || !whole(come) {
        return None;
    }
    let mut out = Vec::with_capacity(start + come.len() + rest.len());
    out.extend_from_slice(text.get(..start)?);
    out.extend_from_slice(come);
    out.extend_from_slice(rest);
    let same = gone.iter().zip(come).take_while(|(a, b)| a == b).count();
    Some((out, start + same))
}

impl SideDiff {
    /// The new content out of the old one: every hunk at exactly its place.
    #[must_use]
    pub fn forward(&self, old: &[u8]) -> Option<Vec<u8>> {
        let mut text = old.to_vec();
        // From the end on, so the places of the others stay right.
        for hunk in self.hunks.iter().rev() {
            text = hunk.forward(&text)?;
        }
        Some(text)
    }
}

impl FileHunks {
    /// One of the two diffs.
    #[must_use]
    pub fn side(&self, side: HunkSide) -> Option<&SideDiff> {
        match side {
            HunkSide::Staged => self.staged.as_ref(),
            HunkSide::Unstaged => self.unstaged.as_ref(),
        }
    }

    /// Both sides in the order of the file: the index is what the two have in common, so its
    /// lines give the places. In the same lines the staged hunk comes first.
    #[must_use]
    pub fn in_order(&self) -> Vec<(HunkSide, usize)> {
        let mut all: Vec<(u32, HunkSide, usize)> = Vec::new();
        for side in [HunkSide::Staged, HunkSide::Unstaged] {
            let hunks = self.side(side).map_or(&[][..], |diff| &diff.hunks);
            all.extend(
                hunks
                    .iter()
                    .enumerate()
                    .map(|(index, hunk)| (hunk.in_index(side).start, side, index)),
            );
        }
        all.sort_unstable();
        all.into_iter()
            .map(|(_, side, index)| (side, index))
            .collect()
    }

    /// The number of lines of both diffs.
    #[must_use]
    pub fn line_count(&self) -> usize {
        let of = |side: Option<&SideDiff>| {
            side.map_or(0, |diff| {
                diff.hunks.iter().map(|hunk| hunk.lines.len() + 1).sum()
            })
        };
        of(self.staged.as_ref()) + of(self.unstaged.as_ref())
    }

    /// The line of the file for a line of the index.
    #[must_use]
    pub fn in_file(&self, line: u32) -> u32 {
        let mut shift = 0_i64;
        for hunk in self.unstaged.iter().flat_map(|diff| &diff.hunks) {
            if hunk.old_start + hunk.old_count > line {
                break;
            }
            shift += i64::from(hunk.new_count) - i64::from(hunk.old_count);
        }
        u32::try_from((i64::from(line) + shift).max(1)).unwrap_or(1)
    }
}

impl Hunk {
    /// The first changed line and the end, as lines of the index.
    #[must_use]
    pub fn in_index(&self, side: HunkSide) -> Range<u32> {
        let mut next = match (side, self.old_count, self.new_count) {
            (HunkSide::Staged, _, 0) => self.new_start + 1,
            (HunkSide::Staged, ..) => self.new_start,
            (HunkSide::Unstaged, 0, _) => self.old_start + 1,
            (HunkSide::Unstaged, ..) => self.old_start,
        };
        let not_there = match side {
            HunkSide::Staged => RowKind::Removed,
            HunkSide::Unstaged => RowKind::Added,
        };
        let (mut first, mut end) = (None, next);
        for line in &self.lines {
            let changed = line.kind != RowKind::Context;
            if changed {
                first.get_or_insert(next);
            }
            if line.kind != not_there {
                next += 1;
            }
            if changed {
                end = next;
            }
        }
        first.unwrap_or(end)..end
    }
}

/// The hunks of both sides as the screen shows them.
#[derive(Clone, Debug)]
pub struct DiffHunks {
    pub file: Arc<FileHunks>,
    /// Which hunk stands where.
    pub order: Vec<(HunkSide, usize)>,
    /// The same hunks as rows, in the same order.
    pub shown: Vec<DiffHunk>,
}

impl DiffHunks {
    #[must_use]
    pub fn new(file: Arc<FileHunks>) -> Self {
        let order = file.in_order();
        let shown = order
            .iter()
            .filter_map(|(side, index)| Some(file.side(*side)?.hunks.get(*index)?.shown()))
            .collect();
        Self { file, order, shown }
    }

    /// The hunk at one place of the screen.
    #[must_use]
    pub fn hunk(&self, at: usize) -> Option<(HunkSide, &Hunk)> {
        let (side, index) = *self.order.get(at)?;
        Some((side, self.file.side(side)?.hunks.get(index)?))
    }

    /// The row of the header of a hunk, counted over all hunks.
    #[must_use]
    pub fn first_row(&self, at: usize) -> usize {
        self.shown
            .iter()
            .take(at)
            .map(|hunk| hunk.rows.len() + 1)
            .sum()
    }

    /// The hunk that a row belongs to.
    #[must_use]
    pub fn at_row(&self, row: usize) -> usize {
        let above = |at: &usize| self.first_row(*at) <= row;
        (0..self.shown.len()).take_while(above).last().unwrap_or(0)
    }

    /// The rows of all hunks, with one for each header.
    #[must_use]
    pub fn row_count(&self) -> usize {
        self.first_row(self.shown.len())
    }

    /// The chosen hunk and the first row after `old` was read anew: the same change where it is
    /// still there, also on the other side, or else what is at its place now.
    #[must_use]
    pub fn follow(&self, old: &Self, chosen: usize, top: usize) -> (usize, usize) {
        let Some((side, hunk)) = old.hunk(chosen) else {
            return (0, 0);
        };
        let place = hunk.in_index(side).start;
        let same = |at: &usize| {
            self.hunk(*at).is_some_and(|(_, now)| {
                let changes = |hunk: &Hunk| -> Vec<HunkLine> {
                    let changed = |line: &&HunkLine| line.kind != RowKind::Context;
                    hunk.lines.iter().filter(changed).cloned().collect()
                };
                changes(now) == changes(hunk)
            })
        };
        let distance = |at: &usize| {
            self.hunk(*at).map_or(u32::MAX, |(side, hunk)| {
                hunk.in_index(side).start.abs_diff(place)
            })
        };
        let all = 0..self.order.len();
        let now = all
            .clone()
            .filter(same)
            .min_by_key(distance)
            .or_else(|| {
                all.clone().find(|at| {
                    self.hunk(*at)
                        .is_some_and(|(side, hunk)| hunk.in_index(side).start >= place)
                })
            })
            .unwrap_or(all.end.saturating_sub(1));
        // The header stays at its height of the screen.
        let above = old.first_row(chosen).saturating_sub(top);
        let into = top.saturating_sub(old.first_row(chosen));
        let into = into.min(self.shown.get(now).map_or(0, |hunk| hunk.rows.len()));
        (now, (self.first_row(now) + into).saturating_sub(above))
    }
}

/// What the drawing of a file with hunks needs.
#[derive(Clone, Copy, Debug)]
pub struct SidedDiff<'a> {
    pub path: &'a str,
    pub hunks: &'a DiffHunks,
    /// The hunk that the keys act on while the diff has them.
    pub chosen: usize,
    /// The first row that is drawn, counted over all hunks with one for each header.
    pub top: usize,
}

impl SidedDiff<'_> {
    /// The line of the file for an editor: the first added one from the top of the screen on,
    /// of the chosen hunk only or of all.
    #[must_use]
    pub fn file_line(&self, only_chosen: bool) -> u32 {
        let mut fallback = None;
        for at in 0..self.hunks.order.len() {
            if only_chosen && at != self.chosen {
                continue;
            }
            let Some((side, hunk)) = self.hunks.hunk(at) else {
                continue;
            };
            let in_file = |line: u32| match side {
                HunkSide::Staged => self.hunks.file.in_file(line),
                HunkSide::Unstaged => line,
            };
            let first = self.hunks.first_row(at) + 1;
            for (index, row) in self.hunks.shown[at].rows.iter().enumerate() {
                if row.kind == RowKind::Added
                    && let Some(line) = row.new_no
                {
                    if first + index >= self.top {
                        return in_file(line).max(1);
                    }
                    fallback.get_or_insert(in_file(line).max(1));
                }
            }
            fallback.get_or_insert(in_file(hunk.changed_lines().0).max(1));
        }
        fallback.unwrap_or(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn diff(mode: &str, body: &str) -> Vec<u8> {
        let (old, new) = ("a".repeat(40), "b".repeat(40));
        format!("diff --git a/x b/x\nindex {old}..{new} {mode}\n--- a/x\n+++ b/x\n{body}")
            .into_bytes()
    }

    fn side(body: &str) -> SideDiff {
        parse_side(&diff("100644", body)).unwrap().unwrap().1
    }

    #[test]
    fn a_hunk_changes_its_own_place_and_nothing_else() {
        // Two equal places: only the one that the header names is taken.
        let text = b"a\nx\nb\na\nx\nb\n";
        let hunk = &side("@@ -4,3 +4,3 @@ fn\n a\n-x\n+y\n b\n").hunks[0];
        assert_eq!(
            hunk.forward(text).unwrap(),
            b"a\nx\nb\na\ny\nb\n",
            "the second place"
        );
        assert_eq!(hunk.section, b"fn");
        let moved = b"new\na\nx\nb\na\nx\nb\n";
        assert_eq!(hunk.forward(moved), None, "nothing is searched for");
        let (back, first) = hunk.backward(b"a\nx\nb\na\ny\nb\n").unwrap();
        assert_eq!((back.as_slice(), first), (&text[..], 8));
    }

    #[test]
    fn line_ends_and_a_missing_last_one_stay() {
        let hunk =
            &side("@@ -1,2 +1,2 @@\n a\r\n-b\n\\ No newline at end of file\n+c\r\n").hunks[0];
        assert_eq!(hunk.forward(b"a\r\nb").unwrap(), b"a\r\nc\r\n");
        assert_eq!(hunk.backward(b"a\r\nc\r\n").unwrap().0, b"a\r\nb");
        assert_eq!(hunk.forward(b"a\r\nb\n"), None);
        assert_eq!(hunk.forward(b"a\nb"), None);
        // Git says it in the language of the person.
        let hunk = &side("@@ -0,0 +1 @@\n+c\n\\ Kein Zeilenumbruch am Dateiende.\n").hunks[0];
        assert_eq!(hunk.forward(b"").unwrap(), b"c");
        assert_eq!(hunk.backward(b"c").unwrap().0, b"");
    }

    #[test]
    fn a_line_that_looks_like_a_header_is_a_line() {
        let hunk = &side("@@ -1,2 +1,2 @@\n--- a\n-@@ -1 +1 @@\n+++ b\n+\\ x\n").hunks[0];
        assert_eq!(
            hunk.forward(b"-- a\n@@ -1 +1 @@\n").unwrap(),
            b"++ b\n\\ x\n"
        );
    }

    #[test]
    fn all_hunks_together_give_the_new_text() {
        let both = side("@@ -1,2 +1,3 @@\n+0\n 1\n 2\n@@ -9,2 +10 @@\n 9\n-10\n");
        let old = b"1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";
        assert_eq!(
            both.forward(old).unwrap(),
            b"0\n1\n2\n3\n4\n5\n6\n7\n8\n9\n"
        );
        assert_eq!(both.hunks[0].place(), "line 1");
        assert_eq!(both.hunks[1].place(), "after line 10");
    }

    #[test]
    fn places_are_lines_of_the_new_side() {
        let place = |body: &str| side(body).hunks[0].place();
        assert_eq!(
            place("@@ -1,3 +1,4 @@\n a\n-b\n+c\n+d\n e\n"),
            "lines 2\u{2013}3"
        );
        assert_eq!(place("@@ -1,2 +1 @@\n-a\n b\n"), "at the top");
        assert_eq!(place("@@ -1 +0,0 @@\n-a\n"), "at the top");
        assert_eq!(
            place("@@ -1,5 +1,3 @@\n a\n-b\n c\n-d\n e\n"),
            "line 2",
            "the line between two that are gone"
        );
    }

    #[test]
    fn every_other_kind_of_change_is_for_the_whole_file() {
        let old = "a".repeat(40);
        let head = "diff --git a/x b/x\n";
        let of = |text: String| parse_side(text.as_bytes()).unwrap_err();
        assert_eq!(parse_side(b""), Ok(None));
        assert_eq!(of(format!("{head}new file mode 100644\n")), WholeOnly::New);
        assert_eq!(
            of(format!("{head}deleted file mode 100644\n")),
            WholeOnly::Deleted
        );
        assert_eq!(of(format!("{head}old mode 100644\n")), WholeOnly::Mode);
        assert_eq!(
            of(format!(
                "{head}index {old}..{old} 100644\nBinary files a/x and b/x differ\n"
            )),
            WholeOnly::Binary
        );
        assert_eq!(of("* Unmerged path x\n".into()), WholeOnly::Conflicted);
        for (mode, why) in [
            ("160000", WholeOnly::Submodule),
            ("120000", WholeOnly::Link),
            ("", WholeOnly::Unsure),
        ] {
            let raw = diff(mode, "@@ -1 +1 @@\n-a\n+b\n");
            assert_eq!(parse_side(&raw).unwrap_err(), why, "{mode}");
        }
        // A diff that ends too early, and one with a line too many.
        for body in ["@@ -1,2 +1 @@\n-a\n+b\n", "@@ -1 +1 @@\n-a\n+b\n c\n"] {
            assert!(parse_side(&diff("100644", body)).is_err(), "{body}");
        }
        for why in [WholeOnly::New, WholeOnly::Unsure, WholeOnly::Conflicted] {
            assert!(why.text().ends_with('.'), "{}", why.text());
        }
    }

    #[test]
    fn both_sides_stand_in_the_order_of_the_file() {
        let staged = side("@@ -1,2 +1,3 @@\n+0\n 1\n 2\n@@ -20,2 +21,2 @@\n-a\n+b\n c\n");
        let unstaged = side("@@ -10,2 +10,4 @@\n x\n+y\n+z\n w\n@@ -21,2 +23,2 @@\n-b\n+c\n c\n");
        let file = FileHunks {
            path: "x".into(),
            mode: "100644".into(),
            staged: Some(staged),
            unstaged: Some(unstaged),
        };
        use HunkSide::{Staged, Unstaged};
        assert_eq!(
            file.in_order(),
            [(Staged, 0), (Unstaged, 0), (Staged, 1), (Unstaged, 1)]
        );
        assert_eq!(file.in_file(5), 5);
        assert_eq!(file.in_file(15), 17);
        assert_eq!(file.line_count(), 4 + 4 + 5 + 4);
    }

    #[test]
    fn the_choice_follows_its_change_to_the_other_side() {
        let two = "@@ -1,2 +1,3 @@\n+0\n 1\n 2\n@@ -20,2 +21,2 @@\n-a\n+b\n c\n";
        let file = |staged: Option<&str>, unstaged: Option<&str>| {
            DiffHunks::new(Arc::new(FileHunks {
                path: "x".into(),
                mode: "100644".into(),
                staged: staged.map(side),
                unstaged: unstaged.map(side),
            }))
        };
        let before = file(None, Some(two));
        assert_eq!((before.first_row(1), before.row_count()), (4, 8));
        let after = file(
            Some("@@ -20,2 +20,2 @@\n-a\n+b\n c\n"),
            Some("@@ -1,2 +1,3 @@\n+0\n 1\n 2\n"),
        );
        assert_eq!(after.order[1], (HunkSide::Staged, 0));
        assert_eq!(after.follow(&before, 1, 2), (1, 2));
        // It is gone: the one at its place has the choice, and at the end the last one.
        let gone = file(None, Some("@@ -1,2 +1,3 @@\n+0\n 1\n 2\n"));
        assert_eq!(gone.follow(&before, 1, 6).0, 0);
        let view = |hunks, chosen, top| {
            SidedDiff {
                path: "x",
                hunks,
                chosen,
                top,
            }
            .file_line(true)
        };
        assert_eq!(view(&before, 0, 0), 1);
        assert_eq!(view(&before, 1, 4), 21);
        assert_eq!(
            view(&after, 1, 4),
            21,
            "a staged line, moved by the hunk above"
        );
    }

    #[test]
    fn a_text_that_is_not_utf8_is_shown_and_kept() {
        let mut raw = diff("100644", "@@ -1 +1 @@\n-");
        raw.extend_from_slice(b"\xe4\n+\xf6\n");
        let (_, side) = parse_side(&raw).unwrap().unwrap();
        assert_eq!(side.forward(b"\xe4\n").unwrap(), b"\xf6\n");
        assert_eq!(side.hunks[0].shown().rows[1].text, "\u{fffd}");
    }
}
