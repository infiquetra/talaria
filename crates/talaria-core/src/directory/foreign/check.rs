//! Whether an import reads back as the conversation it was made from.
//!
//! Hermes hands an import out as it would show it: a few texts are left out or replaced there.
//! A copy is made only from text that is unchanged.

use super::{Turn, is_cut};

/// One row of an import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveRow {
    pub turn: Turn,
    /// The text can be another one than Hermes keeps.
    pub is_altered: bool,
}

impl ArchiveRow {
    /// A row of a history, which can show another text than the one that is kept.
    #[must_use]
    pub fn shown(turn: Turn, is_marked: bool) -> Self {
        let is_altered = is_marked || is_replaced(&turn);
        Self { turn, is_altered }
    }

    /// A row of an export, which holds the text as it is kept.
    #[must_use]
    pub const fn written(turn: Turn) -> Self {
        Self {
            turn,
            is_altered: false,
        }
    }
}

/// Why the rows can't be trusted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// A row is missing or is not what was written.
    Changed,
}

/// The turns to copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub turns: Vec<Turn>,
    /// Newer turns that are in the log and can't be added in full.
    pub missing: u64,
}

/// What a text with a file or a picture turns into. The original is not in the row then.
const REPLACED: [&str; 4] = [
    "[Audio attached at:",
    "[Video attached at:",
    "@image:",
    "[image preview withheld:",
];

/// Check the rows of an import against the end of the log, and add what the log has since then.
///
/// `count` is the number of rows Hermes says it has. `preview` holds the last turns of a log of
/// `total` turns, each cut at the limit of a preview; it is empty when there is no log at hand.
pub fn check_archive(
    rows: Vec<ArchiveRow>,
    count: u64,
    preview: &[Turn],
    total: u64,
) -> Result<Checked, Doubt> {
    let is_whole = !rows.is_empty()
        && rows.len() as u64 == count
        && rows
            .iter()
            .enumerate()
            .all(|(index, row)| row.turn.is_person == (index % 2 == 0) && !row.is_altered);
    if !is_whole {
        return Err(Doubt::Changed);
    }
    let mut turns: Vec<Turn> = rows.into_iter().map(|row| row.turn).collect();
    let held = turns.len() as u64;
    let first = total.saturating_sub(preview.len() as u64);
    if preview.is_empty() || first >= held {
        // The end of the log starts after the end of the import, or nobody has it.
        let missing = if preview.is_empty() {
            0
        } else {
            total.saturating_sub(held)
        };
        return Ok(Checked { turns, missing });
    }
    // The turns that both have. Only the last one can have grown, in the log or in the import.
    let overlap = usize::try_from(held.min(total) - first).unwrap_or(preview.len());
    let start = usize::try_from(first).unwrap_or(usize::MAX);
    for (offset, seen) in preview.iter().take(overlap).enumerate() {
        let kept = &turns[start + offset];
        let is_last = offset + 1 == overlap;
        let is_same = kept.is_person == seen.is_person
            && (kept.text == seen.text
                || (is_cut(&seen.text) || is_last) && kept.text.starts_with(&seen.text)
                || is_last && seen.text.starts_with(&kept.text));
        if !is_same {
            return Err(Doubt::Changed);
        }
    }
    let last = &preview[overlap - 1];
    let has_grown = last.text.len() > turns[start + overlap - 1].text.len();
    let newer = &preview[overlap..];
    if newer.is_empty() && !has_grown {
        return Ok(Checked { turns, missing: 0 });
    }
    let is_readable =
        !newer.iter().any(|turn| is_cut(&turn.text)) && (!has_grown || !is_cut(&last.text));
    if !is_readable {
        let missing = (newer.len() as u64).max(1);
        return Ok(Checked { turns, missing });
    }
    if has_grown {
        turns[start + overlap - 1] = last.clone();
    }
    turns.extend(newer.iter().cloned());
    Ok(Checked { turns, missing: 0 })
}

fn is_replaced(turn: &Turn) -> bool {
    turn.is_person && REPLACED.iter().any(|mark| turn.text.contains(mark))
}
