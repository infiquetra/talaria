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
use ratatui::text::Span;
use ratatui::widgets::{Block, Clear, Widget};
use talaria_app::app::{
    ResultsApply, ResultsCompare, ResultsKey, ResultsRow, WorkflowResults, short_commit,
};
use talaria_workflow::worktree::{ApplyMode, ApplyPlan, BranchWork};
use unicode_segmentation::UnicodeSegmentation;

use crate::diff_view::{DiffRenderOptions, diff_lines};
use crate::history::sanitize;
use crate::keys::{Key, KeyCode, KeyKind};
use crate::tool_cell::ToolTheme;
use crate::workflow_view::{WorkflowTheme, clean, put, workflow_block};

/// The keys of the screen and what each does, as the keybinding document lists them. They
/// are fixed: only the key that opens the screen is in the key map.
pub const KEYS: &[(&str, &str)] = &[
    ("Up, Down", "Move the selection, or scroll the diff."),
    (
        "Page Up, Page Down",
        "Move ten rows, or scroll the diff ten rows.",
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
        "Open the review on the selected worktree's folder. Not offered for a saved branch or when the folder is gone.",
    ),
    (
        "A",
        "Ask to apply the selected branch to the checkout the run was started from.",
    ),
    ("Y", "On the card that asks: apply."),
    ("R", "Read the rows again."),
    ("Esc", "Close the card, the diff or the screen."),
];

/// The widest the card that asks is drawn.
const CARD_WIDTH: u16 = 76;
/// The most rows a notice takes above the footer.
const NOTICE_ROWS: usize = 3;
/// How far a row's second line and its warnings are indented.
const INDENT: u16 = 6;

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

/// What a key means on the screen drawn in `area`. It is [`key_input`], except that Y is
/// not a yes to a card the window was too small to show whole.
pub fn route_key(key: Key, results: &WorkflowResults, area: Rect) -> Option<ResultsKey> {
    key_input(key, results).filter(|key| {
        *key != ResultsKey::Confirm || card_whole(Block::bordered().inner(area), results)
    })
}

/// Where the card for an apply goes inside the screen's frame, with its title and lines,
/// and whether every line of it fits there.
struct Card {
    area: Rect,
    title: &'static str,
    lines: Vec<(String, bool)>,
    whole: bool,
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
    let (title, lines) = card_lines(card, usize::from(width - 4));
    let wanted = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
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
        whole: wanted <= inner.height,
    })
}

/// Whether the card that is up, if one is, is on screen whole.
fn card_whole(inner: Rect, results: &WorkflowResults) -> bool {
    results
        .apply
        .as_ref()
        .is_none_or(|card| card_place(inner, card).is_some_and(|card| card.whole))
}

/// `text` as rows no wider than `width`: broken at spaces where it can be, and inside a word
/// only when the word alone is wider than a row. Nothing is left out, so a command or a
/// commit id can be read whole across its rows.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let flat = text.replace(['\r', '\n', '\t'], " ");
    let text = sanitize(&flat);
    let mut rows: Vec<String> = Vec::new();
    let mut row = String::new();
    let mut used = 0;
    for word in text.split(' ').filter(|word| !word.is_empty()) {
        let wide = Span::raw(word).width();
        if used > 0 && used + 1 + wide <= width {
            row.push(' ');
            row.push_str(word);
            used += 1 + wide;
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

/// The hints for what is in front, joined so that they fit `width` when they can. `whole`
/// is whether the card that is up could be drawn whole.
fn footer(results: &WorkflowResults, width: u16, whole: bool) -> String {
    let hints: Vec<&str> = match (&results.apply, &results.compare) {
        (Some(ResultsApply::Confirm { .. }), _) if !whole => {
            vec!["Window too small to apply", "Esc cancel"]
        }
        (Some(ResultsApply::Confirm { .. }), _) => vec!["Y apply", "Esc cancel"],
        (Some(ResultsApply::Planning(_)), _) => vec!["Esc cancel"],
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
    let fits = |text: &str| Span::raw(text).width() <= usize::from(width);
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

/// A labelled value of the card, wrapped under its own start.
fn field(label: &str, value: &str, width: usize) -> Vec<String> {
    let pad = 6;
    wrap(value, width.saturating_sub(pad))
        .into_iter()
        .enumerate()
        .map(|(n, piece)| format!("{:<pad$}{piece}", if n == 0 { label } else { "" }))
        .collect()
}

/// The title and lines of the card for where an apply stands. The flag marks a warning.
fn card_lines(card: &ResultsApply, width: usize) -> (&'static str, Vec<(String, bool)>) {
    let plain = |rows: Vec<String>| rows.into_iter().map(|row| (row, false)).collect::<Vec<_>>();
    match card {
        ResultsApply::Planning(_) => (
            "Apply",
            vec![
                ("Reading the checkout\u{2026}".to_owned(), false),
                (String::new(), false),
                ("Esc cancel".to_owned(), false),
            ],
        ),
        ResultsApply::Confirm { plan, drift } => {
            let mut lines = plan_lines(plan, width);
            if let Some(drift) = drift {
                lines.push((String::new(), false));
                let warning = format!(
                    "! The {drift}. What is applied is the branch above at the commit above, not what the folder holds."
                );
                lines.extend(wrap(&warning, width).into_iter().map(|row| (row, true)));
            }
            lines.push((String::new(), false));
            lines.extend(plain(wrap(
                "Nothing is pushed, merged or deleted. The worktree and its branch are kept.",
                width,
            )));
            lines.push((String::new(), false));
            lines.push(("Y apply \u{b7} Esc cancel".to_owned(), false));
            ("Apply to your checkout?", lines)
        }
        ResultsApply::Applying(plan) => {
            let mut lines = plan_lines(plan, width);
            lines.push((String::new(), false));
            lines.push(("Applying\u{2026}".to_owned(), false));
            ("Apply", lines)
        }
        ResultsApply::Refused(refused) => {
            let mut lines: Vec<(String, bool)> = wrap(&refused.reason, width)
                .into_iter()
                .map(|row| (row, true))
                .collect();
            if let Some(manual) = &refused.manual {
                lines.push((String::new(), false));
                lines.push(("To apply it by hand:".to_owned(), false));
                lines.extend(plain(wrap(manual, width)));
            }
            lines.push((String::new(), false));
            lines.push(("Esc close".to_owned(), false));
            ("Nothing was applied", lines)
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
            ("Applied", lines)
        }
    }
}

/// What a plan would do: the branch and commit it takes, where it puts them, and how.
fn plan_lines(plan: &ApplyPlan, width: usize) -> Vec<(String, bool)> {
    let onto = format!(
        "{} in {} (now at {})",
        plan.target_branch,
        plan.target_root.to_string_lossy(),
        short_commit(&plan.target_head)
    );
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
    [
        ("From", plan.source_branch.as_str()),
        ("At", plan.source_commit.as_str()),
        ("Onto", onto.as_str()),
        ("How", how.as_str()),
    ]
    .into_iter()
    .flat_map(|(label, value)| field(label, value, width))
    .map(|row| (row, false))
    .collect()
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
        styles: &crate::theme::surfaces::ViewStyles,
    ) {
        Self::render_inner(area, buf, results, theme, diff, Some(styles));
    }

    fn render_inner(
        area: Rect,
        buf: &mut Buffer,
        results: &WorkflowResults,
        theme: &WorkflowTheme,
        diff: &ToolTheme,
        styles: Option<&crate::theme::surfaces::ViewStyles>,
    ) {
        let block = workflow_block("Workflow results", theme, styles);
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
        put(
            inner,
            inner.height - 1,
            &footer(results, inner.width, card_whole(inner, results)),
            theme.muted,
            buf,
        );
        // The notice sits above the footer, and the body takes what is left between.
        let notice = results
            .notice
            .as_deref()
            .map(|text| wrap(text, usize::from(inner.width)))
            .unwrap_or_default();
        let room = usize::from(inner.height.saturating_sub(2));
        let notice_rows = notice.len().min(NOTICE_ROWS).min(room);
        let body_rows = room - notice_rows;
        for (n, row) in notice.iter().take(notice_rows).enumerate() {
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
            None => Self::draw_list(body, buf, results, theme),
        }
        if let Some(card) = &results.apply {
            Self::draw_card(inner, buf, card, theme, styles);
        }
    }

    fn draw_list(area: Rect, buf: &mut Buffer, results: &WorkflowResults, theme: &WorkflowTheme) {
        if area.height == 0 {
            return;
        }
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
        }
    }

    fn draw_compare(
        area: Rect,
        buf: &mut Buffer,
        results: &WorkflowResults,
        compare: &ResultsCompare,
        theme: &WorkflowTheme,
        diff: &ToolTheme,
        styles: Option<&crate::theme::surfaces::ViewStyles>,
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
        let options = DiffRenderOptions {
            width: body.width,
            indent: 0,
            max_rows: Some(compare.scroll + rows),
            theme: diff_theme,
            color: true,
        };
        let (diffed, more) = diff_lines(&loaded.model, &options);
        // The diff names each file itself only when there is more than one.
        let mut lines: Vec<ratatui::text::Line<'static>> = match &loaded.model.files[..] {
            [only] => vec![ratatui::text::Line::styled(
                clean(only.display_path().unwrap_or_default(), body.width),
                options.theme.diff_file,
            )],
            _ => Vec::new(),
        };
        lines.extend(diffed);
        if more == 0 {
            for note in &loaded.model.notes {
                lines.push(ratatui::text::Line::styled(
                    clean(note, body.width),
                    options.theme.diff_note,
                ));
            }
            if loaded.cut > 0 {
                lines.push(ratatui::text::Line::styled(
                    clean(
                        &format!(
                            "Diff cut here; {} more. Run git diff {} {} in a shell for the rest.",
                            count(loaded.cut, "line", "lines"),
                            short_commit(&compare.from.tip),
                            short_commit(&compare.to.tip)
                        ),
                        body.width,
                    ),
                    options.theme.diff_note,
                ));
            }
        }
        for (y, line) in lines.iter().skip(compare.scroll).take(rows).enumerate() {
            let y = body.y + u16::try_from(y).unwrap_or(0);
            buf.set_line(body.x, y, line, body.width);
        }
    }

    fn draw_card(
        inner: Rect,
        buf: &mut Buffer,
        card: &ResultsApply,
        theme: &WorkflowTheme,
        styles: Option<&crate::theme::surfaces::ViewStyles>,
    ) {
        let Some(placed) = card_place(inner, card) else {
            return;
        };
        Clear.render(placed.area, buf);
        let block = workflow_block(placed.title, theme, styles);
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
}
