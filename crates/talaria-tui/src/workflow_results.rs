//! The workflow results screen: one run's agent branches with what each holds, the diff
//! between two of them, and the card that asks before a branch is applied to the checkout
//! the run was started from.
//!
//! The state is the app's ([`WorkflowResults`]). This module says what a key means on the
//! screen as it is now, and draws it. Every name, path and message here comes from a
//! repository an agent wrote to, so all of it is drawn through the sanitizer.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Widget};
use talaria_app::app::{
    ResultsApply, ResultsCompare, ResultsDiff, ResultsKey, ResultsRow, WorkflowResults,
    short_commit,
};
use talaria_workflow::worktree::{ApplyMode, ApplyPlan, BranchWork};
use unicode_segmentation::UnicodeSegmentation;

use crate::chrome;
use crate::diff_view::{DiffRenderOptions, DiffTints, diff_lines_tinted};
use crate::history::sanitize;
use crate::keys::{Key, KeyCode, KeyKind};
use crate::theme::surfaces::{ViewStyles, tokens as t};
use crate::tool_cell::ToolTheme;
use crate::workflow_view::{WorkflowTheme, clean, put, workflow_block};

/// The keys of the screen and what each does, as the keybinding document lists them. They
/// are fixed: only the key that opens the screen is in the key map.
pub const KEYS: &[(&str, &str)] = &[
    (
        "Up, Down",
        "Move the selection, or scroll the diff one row.",
    ),
    (
        "Page Up, Page Down",
        "Move ten rows, or scroll the diff one page.",
    ),
    (
        "Space",
        "Mark or unmark the selected row. Two rows can be marked; a third replaces the older.",
    ),
    (
        "C",
        "Compare the two marked rows: a read-only diff from the first marked to the second.",
    ),
    (
        "Enter",
        "Open a read-only review of the selected worktree's folder. Not offered for a saved branch or when the folder is gone.",
    ),
    (
        "A",
        "Ask to apply the selected branch to the checkout the run was started from.",
    ),
    (
        "Y",
        "On the card that asks: apply. Taken only while the window shows the whole card.",
    ),
    ("N", "On the card that asks: cancel. Nothing is applied."),
    ("R", "Read the rows again."),
    ("Esc", "Close the card, the diff or the screen."),
];

/// The widest the card that asks is drawn.
const CARD_WIDTH: u16 = 76;
/// The most rows a notice takes above the footer.
const NOTICE_ROWS: usize = 3;
/// How far a row's second line and its warnings are indented.
const INDENT: u16 = 6;
/// The columns the card gives the label of a value.
const LABEL_COLUMNS: usize = 6;
/// The fewest columns the card that asks gives a value: a whole commit id on one row.
const VALUE_COLUMNS: usize = 40;

/// What a key means on the screen as it is now. A card takes every key while it is up, then
/// the diff, then the list.
pub fn key_input(key: Key, results: &WorkflowResults) -> Option<ResultsKey> {
    if key.kind == KeyKind::Release || key.mods.ctrl || key.mods.alt || key.mods.super_key {
        return None;
    }
    let letter = match key.code {
        KeyCode::Char(c) => Some(c.to_ascii_lowercase()),
        _ => None,
    };
    if let Some(card) = &results.apply {
        return match card {
            // Only Y says yes: Enter is the list's review key and must not apply by habit.
            ResultsApply::Confirm { .. } if letter == Some('y') => Some(ResultsKey::Confirm),
            // N is the other answer, and it also stops a question that is still being read.
            ResultsApply::Confirm { .. } | ResultsApply::Planning(_) if letter == Some('n') => {
                Some(ResultsKey::Close)
            }
            // Nothing interrupts git while it applies.
            ResultsApply::Applying(_) => None,
            _ if key.code == KeyCode::Esc => Some(ResultsKey::Close),
            _ => None,
        };
    }
    let moving = match key.code {
        KeyCode::Up => Some(ResultsKey::Up),
        KeyCode::Down => Some(ResultsKey::Down),
        KeyCode::PageUp => Some(ResultsKey::PageUp),
        KeyCode::PageDown => Some(ResultsKey::PageDown),
        KeyCode::Esc => Some(ResultsKey::Close),
        _ => None,
    };
    if moving.is_some() || results.compare.is_some() {
        return moving;
    }
    match (key.code, letter) {
        (_, Some(' ')) => Some(ResultsKey::Mark),
        (_, Some('c')) => Some(ResultsKey::Compare),
        (KeyCode::Enter, _) => Some(ResultsKey::Review),
        (_, Some('a')) => Some(ResultsKey::Apply),
        (_, Some('r')) => Some(ResultsKey::Refresh),
        _ => None,
    }
}

/// What a key means on the screen drawn in `area`: [`key_input`], then [`route`].
pub fn route_key(key: Key, results: &WorkflowResults, area: Rect) -> Option<ResultsKey> {
    key_input(key, results).and_then(|key| route(key, results, area))
}

/// What `key` means on the screen drawn in `area`. Two keys depend on what the window
/// shows. Y is not a yes to a card that is not on screen whole. And while a diff is open,
/// the keys that move it become the row to scroll to, counted in rows as they are drawn: a
/// long line takes several, and the last page is the end.
pub fn route(key: ResultsKey, results: &WorkflowResults, area: Rect) -> Option<ResultsKey> {
    let inner = Block::bordered().inner(area);
    if key == ResultsKey::Confirm {
        return (card_fit(inner, results) == CardFit::Whole).then_some(key);
    }
    let Some(compare) = results.compare.as_ref().filter(|_| results.apply.is_none()) else {
        return Some(key);
    };
    let rows = compare_room(inner, results);
    let total = match &compare.diff {
        Some(Ok(loaded)) => {
            compare_lines(compare, loaded, inner.width, &ToolTheme::default(), 0..0).len()
        }
        _ => 0,
    };
    let last = total.saturating_sub(rows);
    let at = compare.scroll.min(last);
    // A page keeps one row of the page before it in view.
    let page = rows.saturating_sub(1).max(1);
    let to = match key {
        ResultsKey::Up => at.saturating_sub(1),
        ResultsKey::Down => (at + 1).min(last),
        ResultsKey::PageUp => at.saturating_sub(page),
        ResultsKey::PageDown => (at + page).min(last),
        other => return Some(other),
    };
    Some(ResultsKey::Scroll(to))
}

/// The notice's rows as drawn, and the rows left for the list or the diff between the
/// run's line at the top and the notice and the footer at the bottom.
fn body_room(inner: Rect, results: &WorkflowResults) -> (Vec<String>, usize) {
    let mut notice = results
        .notice
        .as_deref()
        .map(|text| wrap(text, usize::from(inner.width)))
        .unwrap_or_default();
    let room = usize::from(inner.height.saturating_sub(2));
    notice.truncate(NOTICE_ROWS.min(room));
    let body = room - notice.len();
    (notice, body)
}

/// The rows the diff of a comparison has on screen: the body without the line that names
/// the two commits.
fn compare_room(inner: Rect, results: &WorkflowResults) -> usize {
    body_room(inner, results).1.saturating_sub(1)
}

/// Whether the card that is up can be answered with Y.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CardFit {
    /// Every line of the card is on screen, uncut, and every value is shown as it is.
    Whole,
    /// The window is too short or too narrow for the card.
    TooSmall,
    /// A value of the plan cannot be shown exactly, at any size.
    Inexact,
}

/// Where the card for an apply goes inside the screen's frame, with its title and lines,
/// and whether all of it is there to be read.
struct Card {
    area: Rect,
    title: &'static str,
    lines: Vec<(String, bool)>,
    fit: CardFit,
}

fn card_place(inner: Rect, card: &ResultsApply) -> Option<Card> {
    // The last row is the footer's, which says what the keys do when the card cannot.
    let inner = Rect::new(
        inner.x,
        inner.y,
        inner.width,
        inner.height.saturating_sub(1),
    );
    // A frame and one column of space on each side of the text.
    let width = inner.width.min(CARD_WIDTH);
    if width < 8 || inner.height < 3 {
        return None;
    }
    let text = usize::from(width - 4);
    let (title, lines, exact) = card_lines(card, text, true);
    let wanted = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
    // Every row is there, none is cut at the right, and a card that asks has a value
    // column wide enough that a commit id is never broken.
    let asks = matches!(card, ResultsApply::Confirm { .. });
    let uncut = lines
        .iter()
        .all(|(row, _)| Span::raw(row.as_str()).width() <= text);
    let fit = if !exact {
        CardFit::Inexact
    } else if wanted <= inner.height && uncut && (!asks || text >= LABEL_COLUMNS + VALUE_COLUMNS) {
        CardFit::Whole
    } else {
        CardFit::TooSmall
    };
    // A card that cannot be answered with Y does not name the key.
    let lines = if asks && fit != CardFit::Whole {
        card_lines(card, text, false).1
    } else {
        lines
    };
    let height = wanted.min(inner.height);
    Some(Card {
        area: Rect::new(
            inner.x + (inner.width - width) / 2,
            inner.y + (inner.height - height) / 2,
            width,
            height,
        ),
        title,
        lines,
        fit,
    })
}

/// Whether the card that is up, if one is, is on screen whole. With no room for a card at
/// all it is too small.
fn card_fit(inner: Rect, results: &WorkflowResults) -> CardFit {
    match &results.apply {
        None => CardFit::Whole,
        Some(card) => card_place(inner, card).map_or(CardFit::TooSmall, |card| card.fit),
    }
}

/// `value` as rows no wider than `width` that show every character of it, in order, and
/// nothing else: the rows joined are the value. A row never starts or ends with a space,
/// which could not be seen there, so a run of spaces stays together inside a row.
///
/// `None` when the value cannot be shown that way: it holds something the screen does not
/// draw as it is (a control character, a character with no width, or anything the
/// sanitizer changes), it starts or ends with a space, or it does not fit.
pub(crate) fn exact_rows(value: &str, width: usize) -> Option<Vec<String>> {
    let blank = |piece: &str| piece.chars().all(char::is_whitespace);
    let pieces: Vec<&str> = value.graphemes(true).collect();
    let (first, last) = (pieces.first()?, pieces.last()?);
    if blank(first)
        || blank(last)
        || sanitize(value) != value
        || value.chars().any(char::is_control)
        || pieces.iter().any(|piece| Span::raw(*piece).width() == 0)
    {
        return None;
    }
    let mut rows = Vec::new();
    let mut start = 0;
    while start < pieces.len() {
        let (mut end, mut used) = (start, 0);
        while end < pieces.len() && used + Span::raw(pieces[end]).width() <= width {
            used += Span::raw(pieces[end]).width();
            end += 1;
        }
        if end == start {
            return None;
        }
        if end < pieces.len() {
            while end > start + 1 && (blank(pieces[end - 1]) || blank(pieces[end])) {
                end -= 1;
            }
            if blank(pieces[end - 1]) || blank(pieces[end]) {
                return None;
            }
        }
        rows.push(pieces[start..end].concat());
        start = end;
    }
    Some(rows)
}

/// `text` as rows no wider than `width`: broken at spaces where it can be, and inside a word
/// only when the word alone is wider than a row. No word is left out, so a command or a
/// commit id can be read whole across its rows, and a run of spaces inside a row is kept
/// as it is. The spaces at a break are not drawn.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let flat = text.replace("\r\n", " ").replace(['\r', '\n', '\t'], " ");
    let text = sanitize(&flat);
    let mut rows: Vec<String> = Vec::new();
    let mut row = String::new();
    let mut used = 0;
    // The spaces since the last word: one for the split, and one for each empty piece.
    let mut gap = 0;
    for word in text.split(' ') {
        if word.is_empty() {
            gap += 1;
            continue;
        }
        let spaces = gap + 1;
        gap = 0;
        let wide = Span::raw(word).width();
        if used > 0 && used + spaces + wide <= width {
            row.extend(std::iter::repeat_n(' ', spaces));
            row.push_str(word);
            used += spaces + wide;
            continue;
        }
        if used > 0 {
            rows.push(std::mem::take(&mut row));
            used = 0;
        }
        if wide <= width {
            row.push_str(word);
            used = wide;
            continue;
        }
        for piece in word.graphemes(true) {
            let piece_wide = Span::raw(piece).width();
            if used > 0 && used + piece_wide > width {
                rows.push(std::mem::take(&mut row));
                used = 0;
            }
            row.push_str(piece);
            used += piece_wide;
        }
    }
    if !row.is_empty() || rows.is_empty() {
        rows.push(row);
    }
    rows
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What a branch holds, in words.
fn work_text(work: Option<&BranchWork>) -> String {
    match work {
        Some(work) => format!(
            "{} \u{b7} {} \u{b7} +{} -{}",
            count(work.commits, "commit", "commits"),
            count(work.files, "file", "files"),
            work.lines_added,
            work.lines_removed
        ),
        None => "work not read".to_owned(),
    }
}

/// The last part of a run's branch name with its long digest shortened, for a row: the run
/// is named once at the top, and the card that asks shows the branch name whole.
fn short_branch(branch: &str) -> String {
    let last = branch.rsplit('/').next().unwrap_or(branch);
    match last.split_once('-') {
        Some((digest, rest)) if digest.len() > 12 => {
            format!("{}\u{2026}-{rest}", short_commit(digest))
        }
        _ => last.to_owned(),
    }
}

/// Who a row is: the agent's label, the worktree's short name, or which saved branch.
fn row_name(row: &ResultsRow) -> String {
    if row.saved {
        // `…-saved` is the first save, `…-saved-2` the second.
        let nth = row
            .branch
            .rsplit_once("-saved")
            .map(|(_, rest)| rest.trim_start_matches('-'))
            .filter(|rest| !rest.is_empty());
        return match nth {
            Some(nth) => format!("\u{2514} saved work {nth}"),
            None => "\u{2514} saved work".to_owned(),
        };
    }
    match &row.agent {
        Some(agent) => agent.clone(),
        None => short_branch(&row.call),
    }
}

fn row_state(row: &ResultsRow) -> (String, bool) {
    if row.saved {
        ("saved".to_owned(), false)
    } else if !row.folder_exists {
        ("folder missing".to_owned(), true)
    } else if row.changed_files > 0 {
        (format!("{} uncommitted", row.changed_files), true)
    } else {
        ("clean".to_owned(), false)
    }
}

/// One drawn line of the list, and which row it belongs to.
struct ListLine {
    row: usize,
    indent: u16,
    text: String,
    style: Style,
}

fn list_lines(results: &WorkflowResults, width: u16, theme: &WorkflowTheme) -> Vec<ListLine> {
    let mut lines = Vec::new();
    let inside = usize::from(width.saturating_sub(INDENT + 2)).max(1);
    for (index, row) in results.rows.iter().enumerate() {
        let selected = index == results.selected;
        let base = if selected {
            theme.selected
        } else {
            theme.normal
        };
        let mark = match results.mark_of(row) {
            Some(n) => format!("[{n}]"),
            None => "   ".to_owned(),
        };
        let tip = row
            .tip
            .as_deref()
            .map_or("branch gone", short_commit)
            .to_owned();
        let (state, _) = row_state(row);
        lines.push(ListLine {
            row: index,
            indent: 0,
            text: format!(
                "{} {mark} {} \u{b7} {tip} \u{b7} {state}",
                if selected { ">" } else { " " },
                row_name(row)
            ),
            style: base,
        });
        // The word "branch" goes first when the row is too narrow for all of it.
        let (work, branch) = (work_text(row.work.as_ref()), short_branch(&row.branch));
        let held = format!("{work} \u{b7} branch {branch}");
        lines.push(ListLine {
            row: index,
            indent: INDENT,
            text: if Span::raw(held.as_str()).width() <= inside + 2 {
                held
            } else {
                format!("{work} \u{b7} {branch}")
            },
            style: if selected {
                theme.selected
            } else {
                theme.muted
            },
        });
        let warnings = row.drift().into_iter().chain(row.problem.clone());
        for warning in warnings {
            for (n, piece) in wrap(&warning, inside).into_iter().take(2).enumerate() {
                lines.push(ListLine {
                    row: index,
                    indent: INDENT,
                    text: format!("{} {piece}", if n == 0 { "!" } else { " " }),
                    style: theme.warning,
                });
            }
        }
    }
    lines
}

/// The hints for what is in front, joined so that they fit `width` when they can. `fit` is
/// whether the card that is up can be answered.
fn footer(results: &WorkflowResults, width: u16, fit: CardFit) -> String {
    let fits = |text: &str| Span::raw(text).width() <= usize::from(width);
    // The longest wording that fits, or the shortest when none does.
    let first_fit = |wordings: &[&str]| -> String {
        wordings
            .iter()
            .find(|text| fits(text))
            .or(wordings.last())
            .map(|text| (*text).to_owned())
            .unwrap_or_default()
    };
    let hints: Vec<&str> = match (&results.apply, &results.compare) {
        (Some(ResultsApply::Confirm { .. }), _) => {
            return first_fit(match fit {
                CardFit::Whole => &["Y apply \u{b7} N or Esc cancel", "Y apply  Esc cancel"],
                CardFit::TooSmall => &[
                    "Window too small to apply \u{b7} N or Esc cancel",
                    "Window too small to apply \u{b7} Esc cancel",
                    "Too small to apply \u{b7} Esc cancel",
                    "Esc cancel",
                    "Esc",
                ],
                CardFit::Inexact => &[
                    "A value cannot be shown exactly, so Y does not apply \u{b7} N or Esc cancel",
                    "Cannot be shown exactly \u{b7} Esc cancel",
                    "Esc cancel",
                    "Esc",
                ],
            });
        }
        (Some(ResultsApply::Planning(_)), _) => vec!["N or Esc cancel"],
        (Some(ResultsApply::Applying(_)), _) => vec!["Applying\u{2026}"],
        (Some(ResultsApply::Refused(_) | ResultsApply::Applied(_)), _) => vec!["Esc close"],
        (None, Some(_)) => vec!["\u{2191}\u{2193} scroll", "PgUp PgDn page", "Esc back"],
        (None, None) => vec![
            "Space mark",
            "C compare",
            "Enter review",
            "A apply",
            "Esc close",
        ],
    };
    if results.apply.is_none() && results.compare.is_none() {
        // With room, the keys that move and reload are named too.
        let mut all = vec!["\u{2191}\u{2193} select"];
        all.extend(&hints[..4]);
        all.push("R reload");
        all.push(hints[4]);
        for from in [0, 1] {
            let wide = all[from..].join(" \u{b7} ");
            if fits(&wide) {
                return wide;
            }
        }
    }
    let dotted = hints.join(" \u{b7} ");
    if fits(&dotted) {
        dotted
    } else {
        hints.join("  ")
    }
}

/// The rows of a value under its label: the label on the first row, the same columns of
/// space on the others.
fn labelled(label: &str, rows: Vec<String>) -> Vec<String> {
    rows.into_iter()
        .enumerate()
        .map(|(n, piece)| format!("{:<LABEL_COLUMNS$}{piece}", if n == 0 { label } else { "" }))
        .collect()
}

/// The title and lines of the card for where an apply stands, and whether every value of
/// the plan is shown exactly. The flag on a line marks a warning. `offer` is whether the
/// card that asks names Y.
fn card_lines(
    card: &ResultsApply,
    width: usize,
    offer: bool,
) -> (&'static str, Vec<(String, bool)>, bool) {
    let plain = |rows: Vec<String>| rows.into_iter().map(|row| (row, false)).collect::<Vec<_>>();
    let warned = |rows: Vec<String>| rows.into_iter().map(|row| (row, true)).collect::<Vec<_>>();
    match card {
        ResultsApply::Planning(_) => (
            "Apply",
            vec![
                ("Reading the checkout\u{2026}".to_owned(), false),
                (String::new(), false),
                ("N or Esc cancel".to_owned(), false),
            ],
            true,
        ),
        ResultsApply::Confirm { plan, drift } => {
            let (mut lines, exact) = plan_lines(plan, width);
            if !exact {
                lines.push((String::new(), false));
                lines.extend(warned(wrap(
                    "! A value above cannot be shown exactly as it is: it holds a character the screen does not draw, or a space at its start or end. Talaria does not apply what it cannot show. Use git in a shell.",
                    width,
                )));
            }
            if let Some(drift) = drift {
                lines.push((String::new(), false));
                let warning = format!(
                    "! The {drift}. What is applied is the branch above at the commit above, not what the folder holds."
                );
                lines.extend(warned(wrap(&warning, width)));
            }
            lines.push((String::new(), false));
            lines.extend(plain(wrap(
                "Nothing is pushed, merged or deleted. The worktree and its branch are kept.",
                width,
            )));
            lines.push((String::new(), false));
            let keys = if offer && exact {
                "Y apply \u{b7} N or Esc cancel"
            } else {
                "N or Esc cancel"
            };
            lines.push((keys.to_owned(), false));
            ("Apply to your checkout?", lines, exact)
        }
        ResultsApply::Applying(plan) => {
            let (mut lines, _) = plan_lines(plan, width);
            lines.push((String::new(), false));
            lines.push(("Applying\u{2026}".to_owned(), false));
            ("Apply", lines, true)
        }
        ResultsApply::Refused(refused) => {
            let mut lines = warned(wrap(&refused.reason, width));
            if let Some(manual) = &refused.manual {
                lines.push((String::new(), false));
                lines.push(("To apply it by hand:".to_owned(), false));
                lines.extend(plain(wrap(manual, width)));
            }
            lines.push((String::new(), false));
            lines.push(("Esc close".to_owned(), false));
            ("Nothing was applied", lines, true)
        }
        ResultsApply::Applied(applied) => {
            let plan = &applied.plan;
            let text = format!(
                "{} now holds {} from branch {}, and is at {}.",
                plan.target_branch,
                count(plan.commits, "commit", "commits"),
                short_branch(&plan.source_branch),
                short_commit(&applied.new_head)
            );
            let mut lines = plain(wrap(&text, width));
            lines.push((String::new(), false));
            lines.extend(plain(wrap(
                "Nothing was pushed. The worktree and its branch are kept.",
                width,
            )));
            lines.push((String::new(), false));
            lines.push(("Esc close".to_owned(), false));
            ("Applied", lines, true)
        }
    }
}

/// What a plan would do: the branch and commit it takes, the branch and folder it puts
/// them in, and how. The second value is whether the branch, the commit, the target branch
/// and the folder are each shown exactly: every character, in order, with every space.
fn plan_lines(plan: &ApplyPlan, width: usize) -> (Vec<(String, bool)>, bool) {
    let room = width.saturating_sub(LABEL_COLUMNS);
    let folder = plan.target_root.to_string_lossy();
    let how = match plan.mode {
        ApplyMode::FastForward => format!(
            "fast-forward: {} moves forward {}. No commit is made.",
            plan.target_branch,
            count(plan.commits, "commit", "commits")
        ),
        ApplyMode::CherryPick => format!(
            "cherry-pick: {} replayed onto {}, each as a new commit.",
            if plan.commits == 1 {
                "1 commit is".to_owned()
            } else {
                format!("{} commits are", plan.commits)
            },
            plan.target_branch
        ),
    };
    let mut exact = true;
    // A value that cannot be shown exactly is still drawn, as nearly as it can be.
    let mut as_it_is = |value: &str| {
        exact_rows(value, room).unwrap_or_else(|| {
            exact = false;
            wrap(value, room)
        })
    };
    let from = as_it_is(&plan.source_branch);
    let at = as_it_is(&plan.source_commit);
    let mut onto = as_it_is(&plan.target_branch);
    let now = format!("(now at {})", short_commit(&plan.target_head));
    // Where the target is now goes beside its name when there is room, else below it.
    match onto.last_mut() {
        Some(last) if Span::raw(last.as_str()).width() + 1 + now.len() <= room => {
            last.push(' ');
            last.push_str(&now);
        }
        _ => onto.push(now),
    }
    let within = as_it_is(&folder);
    let lines = [
        ("From", from),
        ("At", at),
        ("Onto", onto),
        ("In", within),
        ("How", wrap(&how, room)),
    ]
    .into_iter()
    .flat_map(|(label, rows)| labelled(label, rows))
    .map(|row| (row, false))
    .collect();
    (lines, exact)
}

/// Every row of a comparison's diff as it is drawn `width` columns wide: the file's name
/// when the diff has one file, the diff with its long lines wrapped, then the notes and the
/// line that says a diff was cut. Changed words are marked only in the rows `visible`
/// names, so counting the rows of a long diff costs no comparing.
fn compare_lines(
    compare: &ResultsCompare,
    loaded: &ResultsDiff,
    width: u16,
    theme: &ToolTheme,
    visible: std::ops::Range<usize>,
) -> Vec<Line<'static>> {
    if loaded.model.files.is_empty() && loaded.model.notes.is_empty() {
        return Vec::new();
    }
    let options = DiffRenderOptions {
        width,
        indent: 0,
        max_rows: None,
        theme: theme.clone(),
        color: true,
    };
    // The diff names each file itself only when there is more than one.
    let mut lines: Vec<Line<'static>> = match &loaded.model.files[..] {
        [only] => vec![Line::styled(
            clean(only.display_path().unwrap_or_default(), width),
            options.theme.diff_file,
        )],
        _ => Vec::new(),
    };
    let before = lines.len();
    let within = visible.start.saturating_sub(before)..visible.end.saturating_sub(before);
    let (diffed, _) = diff_lines_tinted(&loaded.model, &options, DiffTints::default(), within);
    lines.extend(diffed);
    for note in &loaded.model.notes {
        lines.push(Line::styled(clean(note, width), options.theme.diff_note));
    }
    if loaded.cut > 0 {
        lines.push(Line::styled(
            clean(
                &format!(
                    "Diff cut here; {} more. Run git diff {} {} in a shell for the rest.",
                    count(loaded.cut, "line", "lines"),
                    short_commit(&compare.from.tip),
                    short_commit(&compare.to.tip)
                ),
                width,
            ),
            options.theme.diff_note,
        ));
    }
    lines
}

/// Draws the workflow results screen.
pub struct ResultsView;

impl ResultsView {
    /// Draw the screen into `area`.
    pub fn render(
        area: Rect,
        buf: &mut Buffer,
        results: &WorkflowResults,
        theme: &WorkflowTheme,
        diff: &ToolTheme,
    ) {
        Self::render_inner(area, buf, results, theme, diff, None);
    }

    /// Draw the screen with catalogue chrome.
    pub fn render_themed(
        area: Rect,
        buf: &mut Buffer,
        results: &WorkflowResults,
        theme: &WorkflowTheme,
        diff: &ToolTheme,
        styles: &ViewStyles,
    ) {
        Self::render_inner(area, buf, results, theme, diff, Some(styles));
    }

    fn render_inner(
        area: Rect,
        buf: &mut Buffer,
        results: &WorkflowResults,
        theme: &WorkflowTheme,
        diff: &ToolTheme,
        styles: Option<&ViewStyles>,
    ) {
        let mut block = workflow_block("Workflow results", theme, styles);
        if let Some(styles) = styles {
            block = block
                .style(styles.style(t::LIST_BACKGROUND, Style::new()))
                .title_style(styles.style(t::LIST_HEADER, theme.normal))
                .border_style(styles.style(t::BORDER_NORMAL, theme.normal));
        }
        let inner = block.inner(area);
        block.render(area, buf);
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        let applies_to = match &results.source {
            Some(source) => format!(" \u{b7} applies to {}", source.to_string_lossy()),
            None => String::new(),
        };
        put(
            inner,
            0,
            &format!("Run {}{applies_to}", results.run_id),
            theme.muted,
            buf,
        );
        if inner.height < 2 {
            return;
        }
        let hints = footer(results, inner.width, card_fit(inner, results));
        if let Some(styles) = styles {
            buf.set_line(
                inner.x,
                inner.bottom() - 1,
                &chrome::hints(
                    styles,
                    &clean(&hints, inner.width),
                    t::WORKFLOW_METADATA,
                    theme.muted,
                ),
                inner.width,
            );
        } else {
            put(inner, inner.height - 1, &hints, theme.muted, buf);
        }
        // The notice sits above the footer, and the body takes what is left between.
        let (notice, body_rows) = body_room(inner, results);
        for (n, row) in notice.iter().enumerate() {
            let y = 1 + body_rows + n;
            put(
                inner,
                u16::try_from(y).unwrap_or(u16::MAX),
                row,
                theme.warning,
                buf,
            );
        }
        let body = Rect::new(
            inner.x,
            inner.y + 1,
            inner.width,
            u16::try_from(body_rows).unwrap_or(0),
        );
        match &results.compare {
            Some(compare) => Self::draw_compare(body, buf, results, compare, theme, diff, styles),
            None => Self::draw_list(body, buf, results, theme, styles),
        }
        if let Some(card) = &results.apply {
            Self::draw_card(inner, buf, card, theme, styles);
        }
    }

    fn draw_list(
        area: Rect,
        buf: &mut Buffer,
        results: &WorkflowResults,
        theme: &WorkflowTheme,
        styles: Option<&ViewStyles>,
    ) {
        if area.height == 0 {
            return;
        }
        // The list keeps half of the rows.
        let wide = usize::from(area.width);
        let mut joined: Vec<String> = results.joined.iter().flat_map(|l| wrap(l, wide)).collect();
        let most = usize::from(area.height / 2);
        if joined.len() > most {
            let left = joined.len() - most.saturating_sub(1);
            joined.truncate(most.saturating_sub(1));
            let more = format!("\u{2026} {left} more rows; outcome.json of the run has all of it");
            joined.extend((most > 0).then_some(more));
        }
        for (y, row) in joined.iter().enumerate() {
            put(area, y as u16, row, theme.normal, buf);
        }
        let above = joined.len() as u16;
        let area = Rect::new(area.x, area.y + above, area.width, area.height - above);
        if results.rows.is_empty() {
            let text = if results.loaded {
                "This run has no agent worktrees."
            } else {
                "Reading the run's branches\u{2026}"
            };
            put(area, 0, text, theme.muted, buf);
            return;
        }
        let lines = list_lines(results, area.width, theme);
        let room = usize::from(area.height);
        // Keep every line of the selected row in view.
        let last = lines
            .iter()
            .rposition(|line| line.row == results.selected)
            .unwrap_or(0);
        let first = lines
            .iter()
            .position(|line| line.row == results.selected)
            .unwrap_or(0);
        let start = (last + 1).saturating_sub(room).min(first);
        for (y, line) in lines.iter().skip(start).take(room).enumerate() {
            let y = u16::try_from(y).unwrap_or(u16::MAX);
            let indent = line.indent.min(area.width);
            let at = Rect::new(area.x + indent, area.y, area.width - indent, area.height);
            put(at, y, &line.text, line.style, buf);
            if line.row == results.selected
                && let Some(styles) = styles
            {
                chrome::selected_row(
                    buf,
                    Rect::new(area.x, area.y + y, area.width, 1),
                    styles,
                    t::WORKFLOW_SELECTED,
                );
            }
        }
    }

    fn draw_compare(
        area: Rect,
        buf: &mut Buffer,
        results: &WorkflowResults,
        compare: &ResultsCompare,
        theme: &WorkflowTheme,
        diff: &ToolTheme,
        styles: Option<&ViewStyles>,
    ) {
        if area.height == 0 {
            return;
        }
        let name = |branch: &str| {
            results
                .rows
                .iter()
                .find(|row| row.branch == branch)
                .map(|row| match (&row.agent, row.saved) {
                    (Some(agent), true) => format!("saved from {agent}"),
                    _ => row_name(row),
                })
                .unwrap_or_else(|| short_branch(branch))
        };
        put(
            area,
            0,
            &format!(
                "{} {} \u{2192} {} {}",
                short_commit(&compare.from.tip),
                name(&compare.from.branch),
                short_commit(&compare.to.tip),
                name(&compare.to.branch)
            ),
            theme.selected,
            buf,
        );
        let body = Rect::new(area.x, area.y + 1, area.width, area.height - 1);
        let rows = usize::from(body.height);
        if rows == 0 {
            return;
        }
        let loaded = match &compare.diff {
            None => {
                put(body, 0, "Reading the diff\u{2026}", theme.muted, buf);
                return;
            }
            Some(Err(error)) => {
                for (y, row) in wrap(error, usize::from(body.width))
                    .iter()
                    .take(rows)
                    .enumerate()
                {
                    put(
                        body,
                        u16::try_from(y).unwrap_or(u16::MAX),
                        row,
                        theme.warning,
                        buf,
                    );
                }
                return;
            }
            Some(Ok(loaded)) => loaded,
        };
        if loaded.model.files.is_empty() && loaded.model.notes.is_empty() {
            put(
                body,
                0,
                "These two commits hold the same files.",
                theme.muted,
                buf,
            );
            return;
        }
        let diff_theme = match styles {
            Some(styles) if styles.color() => styles.diff_theme(diff.clone()),
            _ => diff.clone(),
        };
        // The last page is the end: the offset is held there however far a key asked.
        let total = compare_lines(compare, loaded, body.width, &diff_theme, 0..0).len();
        let at = compare.scroll.min(total.saturating_sub(rows));
        let lines = compare_lines(compare, loaded, body.width, &diff_theme, at..at + rows);
        for (y, line) in lines.iter().skip(at).take(rows).enumerate() {
            let y = body.y + u16::try_from(y).unwrap_or(0);
            buf.set_line(body.x, y, line, body.width);
        }
    }

    fn draw_card(
        inner: Rect,
        buf: &mut Buffer,
        card: &ResultsApply,
        theme: &WorkflowTheme,
        styles: Option<&ViewStyles>,
    ) {
        let Some(placed) = card_place(inner, card) else {
            return;
        };
        Clear.render(placed.area, buf);
        let mut block = workflow_block(placed.title, theme, styles);
        if let Some(styles) = styles {
            block = block
                .title_style(styles.style(t::DIALOG_TITLE, theme.normal))
                .border_style(styles.style(t::DIALOG_BORDER, theme.normal));
        }
        let within = block.inner(placed.area);
        block.render(placed.area, buf);
        let text = Rect::new(
            within.x + 1,
            within.y,
            within.width.saturating_sub(2),
            within.height,
        );
        for (y, (row, warning)) in placed
            .lines
            .iter()
            .take(usize::from(text.height))
            .enumerate()
        {
            let style = if *warning {
                theme.warning
            } else {
                theme.normal
            };
            put(text, u16::try_from(y).unwrap_or(u16::MAX), row, style, buf);
        }
        if let Some(styles) = styles {
            styles.finish(placed.area, buf, t::DIALOG_BACKGROUND, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_breaks_at_spaces_and_inside_a_word_only_when_it_must() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefghij kl", 4), ["abcd", "efgh", "ij", "kl"]);
        assert_eq!(wrap("", 10), [""]);
        assert_eq!(wrap("a\r\nb\tc", 10), ["a b c"]);
        // A run of spaces inside a row is kept, and the spaces at a break are not drawn.
        assert_eq!(wrap("/a/my  dir here", 20), ["/a/my  dir here"]);
        assert_eq!(wrap("/a/my  dir here", 6), ["/a/my", "dir", "here"]);
        assert_eq!(wrap("  lead and trail  ", 20), ["lead and trail"]);
        // Nothing is dropped: the rows joined are the text without its spaces.
        let command = "git -C /a/long/path cherry-pick ^1111111111 ^2222222222 3333333333";
        for width in [1, 5, 13, 40] {
            let joined: String = wrap(command, width).concat().replace(' ', "");
            assert_eq!(joined, command.replace(' ', ""), "{width}");
        }
    }

    #[test]
    fn a_runs_branch_name_is_shortened_for_a_row_and_never_for_the_card() {
        let branch = format!("talaria/wf/run-1/{}-2", "a".repeat(64));
        assert_eq!(short_branch(&branch), "aaaaaaaaaaaa\u{2026}-2");
        assert_eq!(
            short_branch(&format!("{branch}-saved")),
            "aaaaaaaaaaaa\u{2026}-2-saved"
        );
        assert_eq!(short_branch("main"), "main");
        let plan = ApplyPlan {
            source_branch: branch.clone(),
            source_commit: "1".repeat(40),
            source_base: "0".repeat(40),
            target_root: "/repo".into(),
            target_branch: "main".into(),
            target_head: "7".repeat(40),
            commits: 1,
            mode: ApplyMode::CherryPick,
        };
        let text: String = plan_lines(&plan, 30)
            .0
            .into_iter()
            .flat_map(|(row, _)| {
                row.chars()
                    .filter(|c| !c.is_whitespace())
                    .collect::<Vec<_>>()
            })
            .collect();
        assert!(text.contains(&branch), "{text}");
        assert!(text.contains("1commitisreplayed"), "{text}");
    }

    #[test]
    fn exact_rows_show_every_character_and_never_put_a_space_at_the_edge_of_a_row() {
        assert_eq!(exact_rows("abc", 10), Some(vec!["abc".to_owned()]));
        assert_eq!(
            exact_rows("abcdefgh", 3),
            Some(vec!["abc".to_owned(), "def".to_owned(), "gh".to_owned()])
        );
        // The break moves back so that the two spaces stay inside a row.
        assert_eq!(
            exact_rows("ab  cd", 4),
            Some(vec!["a".to_owned(), "b  c".to_owned(), "d".to_owned()])
        );
        for (value, width) in [("ab  cd", 4), ("/srv/my  dir/x y", 7), ("ab cd ef gh", 4)] {
            let rows = exact_rows(value, width).unwrap_or_else(|| panic!("{value:?} at {width}"));
            assert_eq!(rows.concat(), value, "{width}");
            for row in &rows {
                assert!(Span::raw(row.as_str()).width() <= width, "{row:?}");
                assert!(!row.starts_with(' ') && !row.ends_with(' '), "{row:?}");
            }
        }
        // What cannot be shown as it is, is not shown as something else.
        for value in ["", " a", "a ", "a\tb", "a\nb", "a\u{200b}b", "a\u{7}b"] {
            assert_eq!(exact_rows(value, 20), None, "{value:?}");
        }
        // Spaces that cannot be kept inside a row: a run wider than one, or no two
        // characters side by side to break between.
        assert_eq!(exact_rows("a    b", 3), None);
        assert_eq!(exact_rows("a b c d e f", 3), None);
        assert_eq!(exact_rows("abc", 0), None);
    }
}
