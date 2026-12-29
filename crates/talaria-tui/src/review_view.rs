//! Draw the review overlay: a header, the file list, the diff panel or the commit editor, the
//! notice line and the footer. Reads the view by reference and writes only into the buffer.
//! Issue #245.

use unicode_segmentation::UnicodeSegmentation;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Widget, Wrap};
use talaria_core::review::state::OUTSIDE_REVIEW_ROOTS;
use talaria_core::review::{
    BranchHead, ChangedFile, DiffContent, EditorView, FileStatus, PrLabel, ReviewDecision,
    ReviewFocus, ReviewView, Scope,
};

use crate::diff_view::{DiffRenderOptions, diff_lines_tinted};
use crate::history::sanitize;
use crate::keys::{Action, KeyMap};
use crate::theme::surfaces::{ViewStyles, tokens as t};
use crate::tool_cell::{ToolTheme, WrapRows, cut_to, text_width};

mod hunks;

pub use hunks::review_hunk_step;

/// The most rows that a notice takes. A question says what it would throw away.
const NOTICE_ROWS: u16 = 3;
/// The narrowest window that draws the review.
const MIN_WIDTH: u16 = 60;
/// The shortest window that draws the review.
const MIN_HEIGHT: u16 = 12;
/// From this height the diff panel takes the lower half; below it the diff replaces the list.
const SPLIT_HEIGHT: u16 = 24;
/// The fewest rows the message area of the commit editor gets.
const MIN_EDITOR_ROWS: usize = 5;
/// Shown before the first listing arrives.
const LOADING: &str = "Loading changes\u{2026}";

/// Draw the review into `buf`.
pub fn draw_review(view: &ReviewView<'_>, theme: &ToolTheme, area: Rect, buf: &mut Buffer) {
    draw_review_inner(view, theme, area, buf, None, None);
}

/// Draw a review with catalogue chrome.
pub fn draw_review_themed(
    view: &ReviewView<'_>,
    theme: &ToolTheme,
    area: Rect,
    buf: &mut Buffer,
    styles: &ViewStyles,
) {
    draw_review_inner(view, theme, area, buf, Some(styles), None);
}

/// Local reviews offer the configured editor shortcut. Read-only workflow
/// results use the ordinary renderer without this action.
pub fn draw_editable_review(
    view: &ReviewView<'_>,
    theme: &ToolTheme,
    area: Rect,
    buf: &mut Buffer,
    styles: &ViewStyles,
    keys: &KeyMap,
) {
    let key = keys.label(Action::ReviewOpenFile);
    draw_review_inner(view, theme, area, buf, Some(styles), key.as_deref());
}

fn draw_review_inner(
    view: &ReviewView<'_>,
    theme: &ToolTheme,
    area: Rect,
    buf: &mut Buffer,
    styles: Option<&ViewStyles>,
    editor_key: Option<&str>,
) {
    Clear.render(area, buf);
    if area.is_empty() {
        return;
    }
    let fallback = ViewStyles::default();
    let views = styles.unwrap_or(&fallback);
    let muted = views.style(t::DIALOG_MUTED, theme.meta);
    let text = views.style(t::DIALOG_TEXT, theme.subject);
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        Paragraph::new(format!(
            "Window too small for the review. Use at least {MIN_WIDTH} columns and {MIN_HEIGHT} rows."
        ))
            .style(muted)
            .wrap(Wrap { trim: true })
            .render(
                Rect {
                    height: area.height - 1,
                    ..area
                },
                buf,
            );
        put_line(
            buf,
            area.x,
            area.bottom() - 1,
            &crate::chrome::hints(views, "Esc goes back", t::DIALOG_MUTED, theme.meta),
            area.width,
        );
        return;
    }
    let width = area.width;
    put_line(
        buf,
        area.x,
        area.y,
        &header_line(view, theme, width, views),
        width,
    );
    put(buf, area.x, area.y + 1, &scope_text(view), width, text);
    let footer_y = area.y + area.height - 1;
    let notice_y = footer_y - notice_rows(view, width);
    if let Some(notice) = &view.notice {
        let style = views.style(t::DIALOG_TEXT, theme.output);
        notice_text(notice)
            .style(style)
            .render(Rect::new(area.x, notice_y, width, footer_y - notice_y), buf);
    }
    let footer = match editor_key {
        Some(key)
            if view.cursor.is_some()
                && matches!(view.focus, ReviewFocus::List | ReviewFocus::DiffOnly) =>
        {
            crate::footer::with_recovery(&format!("{key} edit · {}", view.footer), width)
        }
        _ => crate::footer::with_recovery(&view.footer, width),
    };
    let footer = cut_to(&footer, usize::from(width));
    let hints = crate::chrome::hints(views, &footer, t::DIALOG_MUTED, theme.meta);
    put_line(buf, area.x, footer_y, &hints, width);

    let body = Rect::new(area.x, area.y + 2, width, notice_y - area.y - 2);
    if let Some(editor) = &view.editor {
        draw_editor(editor, theme, body, buf, views);
        return;
    }
    let body = if !view.worktrees.is_empty()
        && matches!(
            view.focus,
            ReviewFocus::List | ReviewFocus::Checkouts { .. }
        ) {
        draw_checkouts(view, theme, body, buf, views)
    } else {
        body
    };
    if !view.loaded {
        put(buf, body.x, body.y, LOADING, body.width, muted);
        return;
    }
    if view.files.is_empty() {
        put(buf, body.x, body.y, &empty_text(view), body.width, muted);
        return;
    }
    let tall = area.height >= SPLIT_HEIGHT;
    if diff_has_keys(view) && !tall {
        draw_diff_panel(view, theme, body, buf, styles);
    } else if tall {
        let list_height = body.height / 2;
        let list = Rect::new(body.x, body.y, body.width, list_height);
        let panel = Rect::new(
            body.x,
            body.y + list_height,
            body.width,
            body.height - list_height,
        );
        draw_list(
            view,
            theme,
            list,
            buf,
            views,
            matches!(view.diff, DiffContent::Diff { .. } | DiffContent::Hunks(_)),
        );
        draw_diff_panel(view, theme, panel, buf, styles);
    } else {
        draw_list(view, theme, body, buf, views, false);
    }
}

/// Whether the keys are for the diff, a question about one of its hunks included.
fn diff_has_keys(view: &ReviewView<'_>) -> bool {
    matches!(
        view.focus,
        ReviewFocus::DiffOnly | ReviewFocus::ConfirmDiscardHunk(_)
    )
}

/// The notice over as many lines as it needs.
fn notice_text(notice: &str) -> Paragraph<'static> {
    Paragraph::new(sanitize(notice).into_owned()).wrap(Wrap { trim: true })
}

/// The rows between the body and the footer. One is there also without a notice.
fn notice_rows(view: &ReviewView<'_>, width: u16) -> u16 {
    let rows = view
        .notice
        .as_ref()
        .map_or(1, |notice| notice_text(notice).line_count(width));
    u16::try_from(rows)
        .unwrap_or(NOTICE_ROWS)
        .clamp(1, NOTICE_ROWS)
}

fn checkout_window(view: &ReviewView<'_>, height: u16) -> (usize, usize) {
    let capacity = usize::from((height - 3) / 2).min(6);
    let anchor = match view.focus {
        ReviewFocus::Checkouts { index, .. } => Some(*index),
        _ => view
            .worktrees
            .iter()
            .position(|row| row.canonical.as_deref() == Some(view.folder)),
    };
    ((anchor.unwrap_or(0) + 1).saturating_sub(capacity), capacity)
}

/// Reserve a file list even when every reported checkout needs a warning row.
fn draw_checkouts(
    view: &ReviewView<'_>,
    theme: &ToolTheme,
    area: Rect,
    buf: &mut Buffer,
    views: &ViewStyles,
) -> Rect {
    let selected = match view.focus {
        ReviewFocus::Checkouts { index, .. } => Some(*index),
        _ => None,
    };
    let count = view.worktrees.len();
    let (start, capacity) = checkout_window(view, area.height);
    let mut title = "Where the agent worked".to_owned();
    if count > capacity {
        title.push_str(&format!(" ({}–{} of {count})", start + 1, start + capacity));
    }
    let header = crate::chrome::header(views, &title, t::REVIEW_HEADER, theme.title);
    put_line(buf, area.x, area.y, &header, area.width);
    if selected.is_none() {
        let hint = crate::chrome::hints(views, "Home checkouts", t::DIALOG_MUTED, theme.meta);
        let width = u16::try_from(hint.width()).unwrap_or(0);
        put_line(buf, area.right() - width, area.y, &hint, width);
    }
    let muted = views.style(t::DIALOG_MUTED, theme.meta);
    let normal = views.style(t::LIST_ROW, theme.subject);
    let warning = views.style(t::DIALOG_WARNING, theme.error);
    let mut y = area.y + 1;
    for (index, row) in view.worktrees.iter().enumerate().skip(start).take(capacity) {
        let current = row.canonical.as_deref() == Some(view.folder);
        let marker = if selected == Some(index) {
            "› "
        } else if current {
            "* "
        } else {
            "  "
        };
        let path = row.path.strip_prefix(view.main_root).unwrap_or(&row.path);
        let folder = if path.as_os_str().is_empty() {
            ".".into()
        } else {
            path.to_string_lossy()
        };
        let branch = sanitize(row.branch.as_deref().unwrap_or("detached"));
        let width = usize::from(area.width);
        let branch = cut_to(&branch, width / 3);
        let available = width - 5 - text_width(&branch);
        let room = if row.goal.is_some() {
            available * 2 / 3
        } else {
            available
        };
        let mut line = Line::from(vec![
            Span::styled(marker, muted),
            Span::styled(cut_tail(&sanitize(&folder), room), normal),
            Span::styled(" · ", muted),
            Span::styled(branch, muted),
        ]);
        if let Some(goal) = &row.goal {
            line.push_span(Span::styled(" · ", muted));
            line.push_span(Span::styled(
                cut_to(&sanitize(goal), width.saturating_sub(line.width())),
                muted,
            ));
        }
        put_line(buf, area.x, y, &line, area.width);
        if selected == Some(index) {
            crate::chrome::selected_row(
                buf,
                Rect::new(area.x, y, area.width, 1),
                views,
                t::REVIEW_SELECTION,
            );
        }
        y += 1;
        if row.canonical.is_none() {
            put(
                buf,
                area.x + 2,
                y,
                OUTSIDE_REVIEW_ROOTS,
                area.width - 2,
                warning,
            );
            y += 1;
        }
    }
    Rect::new(area.x, y, area.width, area.bottom() - y)
}

/// Draw one pull-request label, cut to `width` columns.
pub fn draw_pr_label(label: &PrLabel, width: u16) -> Span<'static> {
    let style = crate::theme::legacy::pr_label_style(label.tone);
    Span::styled(cut_to(&label.text, usize::from(width)), style)
}

/// Draw a pull-request label with the catalogue palette.
pub fn draw_pr_label_themed(label: &PrLabel, width: u16, styles: &ViewStyles) -> Span<'static> {
    Span::styled(
        cut_to(&label.text, usize::from(width)),
        styles.pr_label_style(label.tone),
    )
}

/// Write `text` at the position, cut to `width` columns.
fn put(buf: &mut Buffer, x: u16, y: u16, text: &str, width: u16, style: Style) {
    buf.set_stringn(
        x,
        y,
        cut_to(text, usize::from(width)),
        usize::from(width),
        style,
    );
}

/// Write a styled line at the position, cut to `width` columns.
fn put_line(buf: &mut Buffer, x: u16, y: u16, line: &Line<'_>, width: u16) {
    buf.set_line(x, y, line, width);
}

fn short_oid(oid: &str) -> &str {
    oid.get(..7).unwrap_or(oid)
}

fn branch_text(head: &BranchHead) -> String {
    match (&head.head, &head.oid) {
        (Some(name), _) => name.clone(),
        (None, Some(oid)) => format!("detached at {}", short_oid(oid)),
        (None, None) => "detached".to_owned(),
    }
}

fn files_text(count: usize) -> String {
    if count == 1 {
        "1 file".to_owned()
    } else {
        format!("{count} files")
    }
}

fn header_line(
    view: &ReviewView<'_>,
    theme: &ToolTheme,
    width: u16,
    views: &ViewStyles,
) -> Line<'static> {
    let title = sanitize(view.title);
    let folder_text = view.folder.display().to_string();
    let folder = talaria_core::text::sanitize(&folder_text);
    let prefix = format!("Review \u{b7} {title} \u{b7} ");
    let suffix = match view.head {
        Some(head) => format!(
            " \u{b7} {} \u{b7} {} \u{b7} +{} \u{2212}{}",
            sanitize(&branch_text(head)),
            files_text(view.total),
            view.added,
            view.removed
        ),
        None => String::new(),
    };
    let full = format!("{prefix}{folder}{suffix}");
    let right = view.head.map(|head| {
        if head.upstream.is_some() {
            format!("\u{2191}{} \u{2193}{}", head.ahead, head.behind)
        } else {
            "not on origin".to_owned()
        }
    });
    let label_width = |label: &PrLabel| text_width(&label.text) + 1;
    let right_width = right.as_ref().map_or(0, |text| text_width(text) + 1)
        + view.pr.as_ref().map_or(0, label_width);
    let room = usize::from(width).saturating_sub(right_width + 1);
    let left = if text_width(&full) <= room {
        full
    } else {
        fit_repository_path(&prefix, folder.as_ref(), &suffix, room)
    };
    let pad = usize::from(width).saturating_sub(text_width(&left) + right_width);
    let mut spans = vec![
        Span::styled(left, views.style(t::REVIEW_HEADER, theme.title)),
        Span::raw(" ".repeat(pad)),
    ];
    if let Some(right) = right {
        spans.push(Span::styled(
            right,
            views.style(t::DIALOG_MUTED, theme.meta),
        ));
    }
    if let Some(label) = &view.pr {
        spans.push(Span::raw(" "));
        spans.push(draw_pr_label_themed(label, width, views));
    }
    Line::from(spans)
}

/// Keep the repository path when the header is narrower than the full line.
///
/// The title and branch give up columns first. A path that still does not fit
/// keeps its tail, which is what distinguishes neighbouring checkouts.
fn fit_repository_path(prefix: &str, path: &str, suffix: &str, room: usize) -> String {
    let path_shown = if text_width(path) <= room {
        path.to_owned()
    } else {
        cut_tail(path, room)
    };
    let spare = room.saturating_sub(text_width(&path_shown));
    let prefix_shown = cut_to(prefix, spare.min(text_width(prefix)));
    let spare = spare.saturating_sub(text_width(&prefix_shown));
    let suffix_shown = cut_to(suffix, spare);
    format!("{prefix_shown}{path_shown}{suffix_shown}")
}

/// The end of `text`, cut with `…` so it is at most `max` columns.
fn cut_tail(text: &str, max: usize) -> String {
    if max == 0 || text_width(text) <= max {
        return if max == 0 {
            String::new()
        } else {
            text.to_owned()
        };
    }
    let keep = max - 1;
    let mut used = 0;
    let mut start = text.len();
    for (index, cluster) in text.grapheme_indices(true).rev() {
        let columns = text_width(cluster);
        if used + columns > keep {
            break;
        }
        used += columns;
        start = index;
    }
    let mut cut = String::from("\u{2026}");
    cut.push_str(&text[start..]);
    cut
}

fn decision_text(decision: ReviewDecision) -> &'static str {
    match decision {
        ReviewDecision::Approved => "approved",
        ReviewDecision::ChangesRequested => "changes requested",
        ReviewDecision::ReviewRequired => "review required",
    }
}

fn scope_text(view: &ReviewView<'_>) -> String {
    let mut text = match view.scope {
        Scope::Uncommitted => "Uncommitted changes".to_owned(),
        Scope::Branch => match (view.base, view.base_ref) {
            (Some(base), Some(reference)) => format!(
                "Branch changes since {} ({})",
                short_oid(base),
                sanitize(reference)
            ),
            (Some(base), None) => format!("Branch changes since {}", short_oid(base)),
            _ => "Branch changes".to_owned(),
        },
    };
    if view.scope == Scope::Branch {
        text.push_str(" \u{b7} read-only");
    }
    if let Some(decision) = view.review {
        text.push_str(" \u{b7} review: ");
        text.push_str(decision_text(decision));
    }
    text
}

fn empty_text(view: &ReviewView<'_>) -> String {
    match view.scope {
        Scope::Uncommitted => format!(
            "No uncommitted changes in {}.",
            sanitize(&view.folder.display().to_string())
        ),
        Scope::Branch => match view.base {
            None => "No base to compare with: origin has no default branch here.".to_owned(),
            Some(base) => {
                let branch = view
                    .head
                    .map_or_else(|| "this branch".to_owned(), branch_text);
                format!(
                    "No commits on {} since {}.",
                    sanitize(&branch),
                    short_oid(base)
                )
            }
        },
    }
}

fn status_letter(status: FileStatus) -> char {
    match status {
        FileStatus::Modified => 'M',
        FileStatus::Added => 'A',
        FileStatus::Deleted => 'D',
        FileStatus::Renamed => 'R',
        FileStatus::Copied => 'C',
        FileStatus::TypeChanged => 'T',
        FileStatus::Untracked => '?',
        FileStatus::Conflicted => 'U',
    }
}

fn letter_style(status: FileStatus, theme: &ToolTheme, views: &ViewStyles) -> Style {
    match status {
        FileStatus::Added | FileStatus::Untracked => {
            views.style(t::REVIEW_LABEL_SUCCESS, theme.glyph_ok)
        }
        FileStatus::Deleted | FileStatus::Conflicted => {
            views.style(t::REVIEW_LABEL_ERROR, theme.glyph_failed)
        }
        _ => views.style(t::LIST_ROW, theme.subject),
    }
}

fn mark(file: &ChangedFile) -> char {
    match (file.staged, file.unstaged) {
        (true, true) => '\u{25d0}',
        (true, false) => '\u{25cf}',
        _ => ' ',
    }
}

fn counts_text(file: &ChangedFile) -> String {
    if file.is_dir {
        return String::new();
    }
    match (file.added, file.removed) {
        (Some(added), Some(removed)) => format!("+{added} \u{2212}{removed}"),
        _ if file.status == FileStatus::Untracked => "+?".to_owned(),
        _ => "bin".to_owned(),
    }
}

fn path_text(file: &ChangedFile) -> String {
    let mut path = match (&file.orig_path, file.status) {
        (Some(old), FileStatus::Renamed | FileStatus::Copied) => {
            format!("{old} \u{2192} {}", file.path)
        }
        _ => file.path.clone(),
    };
    if file.is_dir && !path.ends_with('/') {
        path.push('/');
    }
    sanitize(&path).into_owned()
}

fn draw_list(
    view: &ReviewView<'_>,
    theme: &ToolTheme,
    area: Rect,
    buf: &mut Buffer,
    views: &ViewStyles,
    show_diff: bool,
) {
    let height = usize::from(area.height);
    if height == 0 {
        return;
    }
    let cursor = view.cursor.unwrap_or(0);
    let start = if cursor >= height {
        cursor + 1 - height
    } else {
        0
    };
    let width = usize::from(area.width);
    let row_style = views.style(t::LIST_ROW, theme.subject);
    let marker_style = views.style(t::REVIEW_HEADER, theme.title);
    let staged = views.style(t::REVIEW_LABEL_SUCCESS, theme.glyph_ok);
    let muted = views.style(t::DIALOG_MUTED, theme.meta);
    for (offset, file) in view.files.iter().skip(start).take(height).enumerate() {
        let selected = view.cursor == Some(start + offset);
        let y = area.y + u16::try_from(offset).unwrap_or(0);
        let counts = counts_text(file);
        let counts_width = text_width(&counts);
        let path_room = width.saturating_sub(5 + counts_width + usize::from(counts_width > 0));
        let path = cut_to(&path_text(file), path_room);
        let path_style = if selected {
            row_style.add_modifier(Modifier::BOLD)
        } else {
            row_style
        };
        let used = 5 + text_width(&path);
        let pad = width.saturating_sub(used + counts_width);
        let line = Line::from(vec![
            Span::styled(if selected { "\u{203a} " } else { "  " }, marker_style),
            Span::styled(
                status_letter(file.status).to_string(),
                letter_style(file.status, theme, views),
            ),
            Span::styled(mark(file).to_string(), staged),
            Span::raw(" "),
            Span::styled(path, path_style),
            Span::raw(" ".repeat(pad)),
            Span::styled(counts, muted),
        ]);
        put_line(buf, area.x, y, &line, area.width);
        if selected && views.active() {
            let row = Rect::new(area.x, y, area.width, 1);
            if show_diff {
                // Keep the diff's added and removed lines as the only tinted rows.
                let accent = views.inline_selection(t::REVIEW_SELECTION, row_style);
                buf.set_style(
                    row,
                    Style {
                        underline_color: accent.fg,
                        ..Style::new().add_modifier(Modifier::UNDERLINED)
                    },
                );
            } else {
                crate::chrome::selected_row(buf, row, views, t::REVIEW_SELECTION);
            }
        }
    }
}

fn draw_diff_panel(
    view: &ReviewView<'_>,
    theme: &ToolTheme,
    area: Rect,
    buf: &mut Buffer,
    styles: Option<&ViewStyles>,
) {
    if area.height == 0 {
        return;
    }
    let fallback = ViewStyles::default();
    let views = styles.unwrap_or(&fallback);
    if let Some(file) = view.cursor.and_then(|index| view.files.get(index)) {
        let glyph = styles.map_or("\u{2500}", |styles| styles.divider_symbol("\u{2500}"));
        let mut rule = format!("{glyph}{glyph} {} {glyph}{glyph}", sanitize(&file.path));
        if let DiffContent::Hunks(diff) = &view.diff {
            let title = format!(
                " {} {glyph}{glyph}",
                hunks::title(diff, diff_has_keys(view))
            );
            let room = usize::from(area.width).saturating_sub(text_width(&title));
            rule = cut_to(&rule, room);
            rule.push_str(&title);
        }
        // Only added and removed lines own a tint in the diff pane.
        let style = views.inline(t::DIFF_FILE, theme.meta);
        put(buf, area.x, area.y, &rule, area.width, style);
    }
    let body = Rect::new(
        area.x,
        area.y + 1,
        area.width,
        area.height.saturating_sub(1),
    );
    if body.height == 0 {
        return;
    }
    match &view.diff {
        DiffContent::Empty => {}
        DiffContent::Message(text) => {
            let style = views.inline(t::DIFF_NOTE, theme.meta);
            put(buf, body.x, body.y, &sanitize(text), body.width, style);
        }
        DiffContent::Hunks(diff) => {
            let tints = styles.map(|styles| styles.diff_tints()).unwrap_or_default();
            let diff_theme = match styles {
                Some(styles) if styles.color() => styles.diff_theme(theme.clone()),
                _ => theme.clone(),
            };
            let choosing = diff_has_keys(view);
            let look = hunks::Look {
                theme,
                diff_theme,
                tints,
                views,
            };
            hunks::draw(*diff, choosing, look, body, buf);
        }
        DiffContent::Diff {
            model,
            scroll,
            cut_note,
            ..
        } => {
            let note_rows = u16::from(cut_note.is_some()).min(body.height);
            let rows = usize::from(body.height - note_rows);
            // The review owns the whole screen, so its added and removed rows may be tinted.
            // The rows take the styles the rewind overlay draws them in: a tint is measured
            // against those, also when no theme file is selected and the rest of the review
            // keeps the terminal's own colours.
            let tints = styles.map(|styles| styles.diff_tints()).unwrap_or_default();
            let diff_theme = match styles {
                Some(styles) if styles.color() => styles.diff_theme(theme.clone()),
                _ => theme.clone(),
            };
            let options = DiffRenderOptions {
                width: body.width,
                indent: 0,
                max_rows: Some(scroll + rows),
                theme: diff_theme,
                color: views.color(),
            };
            let (mut lines, more) =
                diff_lines_tinted(model, &options, tints, *scroll..scroll + rows);
            if more == 0 {
                let room = (scroll + rows).saturating_sub(lines.len());
                for note in model.notes.iter().take(room) {
                    lines.push(Line::styled(
                        cut_to(&sanitize(note), usize::from(body.width)),
                        options.theme.diff_note,
                    ));
                }
            }
            for (offset, line) in lines.iter().skip(*scroll).take(rows).enumerate() {
                let y = body.y + u16::try_from(offset).unwrap_or(0);
                put_line(buf, body.x, y, line, body.width);
            }
            if let Some(note) = cut_note {
                put(
                    buf,
                    body.x,
                    body.y + body.height - 1,
                    note,
                    body.width,
                    views.inline(t::DIFF_NOTE, theme.diff_note),
                );
            }
        }
    }
}

fn draw_editor(
    editor: &EditorView<'_>,
    theme: &ToolTheme,
    area: Rect,
    buf: &mut Buffer,
    views: &ViewStyles,
) {
    let mut y = area.y;
    let bottom = area.y + area.height;
    let header = cut_to(&sanitize(&editor.header), usize::from(area.width));
    let header = crate::chrome::header(views, &header, t::REVIEW_HEADER, theme.title.bold());
    put_line(buf, area.x, y, &header, area.width);
    y += 1;
    let warning_style = views.style(t::DIALOG_WARNING, theme.error);
    for warning in &editor.warnings {
        // Keep room for the message area; the header always shows.
        if usize::from(bottom.saturating_sub(y)) <= MIN_EDITOR_ROWS {
            break;
        }
        put(
            buf,
            area.x,
            y,
            &sanitize(warning),
            area.width,
            warning_style,
        );
        y += 1;
    }
    let rows = usize::from(bottom.saturating_sub(y));
    if rows == 0 {
        return;
    }
    let avail = usize::from(area.width);
    let mut wrapped: Vec<String> = Vec::new();
    for line in editor.text.split('\n') {
        let line = sanitize(line);
        for piece in WrapRows::new(&line, avail.saturating_sub(1).max(1)) {
            wrapped.push(piece.into_owned());
        }
    }
    let first = wrapped.len().saturating_sub(rows);
    let input = views.style(t::REVIEW_INPUT, theme.output);
    for (offset, text) in wrapped.iter().skip(first).enumerate() {
        let row = y + u16::try_from(offset).unwrap_or(0);
        put(buf, area.x, row, text, area.width, input);
    }
    // A reversed blank marks where typing lands.
    let last = wrapped.len().saturating_sub(first + 1);
    let caret_x =
        area.x + u16::try_from(wrapped.last().map_or(0, |text| text_width(text))).unwrap_or(0);
    let caret_y = y + u16::try_from(last).unwrap_or(0);
    if !editor.drafting && caret_x < area.x + area.width && caret_y < bottom {
        let caret = views.style(t::DIALOG_SELECTION, Style::new().reversed());
        buf[(caret_x, caret_y)].set_style(if views.color() {
            caret
        } else {
            caret.reversed()
        });
    }
}

/// Translate the review's scroll in screen lines into complete source rows.
/// Use the same height budget as the diff panel, including its optional cut note.
pub fn review_editor_offset(view: &ReviewView<'_>, theme: &ToolTheme, area: Rect) -> usize {
    let DiffContent::Diff {
        model,
        scroll,
        cut_note,
        ..
    } = &view.diff
    else {
        return 0;
    };
    if *scroll == 0 || area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return 0;
    }
    let mut height = area.height - 3 - notice_rows(view, area.width);
    if area.height >= SPLIT_HEIGHT {
        if *view.focus == ReviewFocus::List && !view.worktrees.is_empty() {
            let (start, capacity) = checkout_window(view, height);
            height -= 1;
            for row in view.worktrees.iter().skip(start).take(capacity) {
                height -= 1 + u16::from(row.canonical.is_none());
            }
        }
        height -= height / 2;
    } else if *view.focus != ReviewFocus::DiffOnly {
        return 0;
    }
    let rows = height.saturating_sub(1 + u16::from(cut_note.is_some()));
    let options = DiffRenderOptions {
        width: area.width,
        indent: 0,
        max_rows: Some(*scroll + usize::from(rows)),
        theme: theme.clone(),
        color: false,
    };
    crate::diff_view::source_rows_above(model, &options, *scroll)
}

#[cfg(test)]
mod tests {
    use ratatui::style::Color;
    use std::path::PathBuf;
    use talaria_core::review::LabelTone;

    use talaria_core::review::{
        BranchHead, GitAction, Listing, RecordView, ReviewInput, ReviewKey, ReviewState,
        ReviewTarget,
    };

    use super::*;

    fn target() -> ReviewTarget {
        ReviewTarget {
            folder: PathBuf::from("repo"),
            main_root: PathBuf::from("repo"),
            session: None,
            record: Some(RecordView {
                branch: "feature".to_owned(),
                base_ref: "origin/main".to_owned(),
                base_commit: "0123456789abcdef".to_owned(),
            }),
            title: "repo".to_owned(),
        }
    }

    fn row(path: &str, status: FileStatus) -> ChangedFile {
        ChangedFile {
            path: path.to_owned(),
            orig_path: None,
            status,
            staged: false,
            unstaged: true,
            added: Some(2),
            removed: Some(1),
            is_dir: false,
        }
    }

    fn listing(files: Vec<ChangedFile>, upstream: bool) -> Listing {
        Listing {
            head: BranchHead {
                oid: Some("fedcba9876".to_owned()),
                head: Some("feature".to_owned()),
                upstream: upstream.then(|| "origin/feature".to_owned()),
                ahead: 3,
                behind: 1,
            },
            total: files.len(),
            files,
            base: Some("0123456789abcdef".to_owned()),
            default_branch: Some("main".to_owned()),
            has_origin: true,
            hooks: 0,
        }
    }

    fn state_with(files: Vec<ChangedFile>) -> ReviewState {
        let (mut state, _) = ReviewState::open(target(), 1.0);
        let _ = state.update(ReviewInput::Listed {
            scope: Scope::Uncommitted,
            result: Ok(listing(files, false)),
        });
        state
    }

    fn screen(state: &ReviewState, width: u16, height: u16) -> Vec<String> {
        let area = Rect::new(0, 0, width, height);
        let mut buf = Buffer::empty(area);
        draw_review(&state.view(), &ToolTheme::default(), area, &mut buf);
        (0..height)
            .map(|y| (0..width).map(|x| buf[(x, y)].symbol()).collect::<String>())
            .collect()
    }

    #[test]
    fn labels_cut_and_take_their_tone() {
        let label = PrLabel {
            text: "#12 draft \u{2713}".to_owned(),
            tone: LabelTone::Success,
        };
        let span = draw_pr_label(&label, 40);
        assert_eq!(span.content, "#12 draft \u{2713}");
        assert_eq!(span.style.fg, Some(Color::Green));
        assert_eq!(draw_pr_label(&label, 6).content.chars().count(), 6);
        assert_eq!(draw_pr_label(&label, 0).content, "");
        for (tone, color) in [
            (LabelTone::Error, Some(Color::Red)),
            (LabelTone::Warning, Some(Color::Yellow)),
            (LabelTone::Accent, Some(Color::Magenta)),
            (LabelTone::Muted, None),
        ] {
            let span = draw_pr_label(
                &PrLabel {
                    text: "x".to_owned(),
                    tone,
                },
                4,
            );
            assert_eq!(span.style.fg, color, "{tone:?}");
        }
    }

    #[test]
    fn a_small_window_says_so_even_at_zero_files() {
        let state = state_with(vec![]);
        let lines = screen(&state, 59, 20);
        assert!(lines[0].starts_with("Window too small for the review."));
        assert!(lines[19].starts_with("Esc goes back"));
        let lines = screen(&state, 80, 11);
        assert!(lines[0].starts_with("Window too small"));
        assert!(lines[10].starts_with("Esc goes back"));
    }

    #[test]
    fn rows_show_letters_marks_counts_and_renames() {
        let mut renamed = row("new.rs", FileStatus::Renamed);
        renamed.orig_path = Some("old.rs".to_owned());
        renamed.staged = true;
        renamed.unstaged = false;
        let mut binary = row("logo.png", FileStatus::Modified);
        binary.added = None;
        binary.removed = None;
        let mut untracked = row("big.log", FileStatus::Untracked);
        untracked.added = None;
        untracked.removed = None;
        let mut folder = row("target/", FileStatus::Untracked);
        folder.is_dir = true;
        folder.added = None;
        folder.removed = None;
        let mut bare_folder = row("cache", FileStatus::Untracked);
        bare_folder.is_dir = true;
        let state = state_with(vec![
            renamed,
            binary,
            untracked,
            folder,
            bare_folder,
            row("clash.rs", FileStatus::Conflicted),
            row("t.rs", FileStatus::TypeChanged),
            row("c.rs", FileStatus::Copied),
        ]);
        let text = screen(&state, 100, 30).join("\n");
        assert!(text.contains("R\u{25cf} old.rs \u{2192} new.rs"), "{text}");
        assert!(text.contains("bin"), "{text}");
        assert!(text.contains("+?"), "{text}");
        assert!(text.contains("target/"), "{text}");
        assert!(text.contains("cache/"), "{text}");
        for letter in ["U ", "T ", "C "] {
            assert!(text.contains(letter), "{letter}: {text}");
        }
    }

    #[test]
    fn a_long_list_scrolls_to_keep_the_cursor_visible() {
        let files: Vec<ChangedFile> = (0..60)
            .map(|n| row(&format!("f{n:02}.rs"), FileStatus::Modified))
            .collect();
        let mut state = state_with(files);
        let _ = state.update(ReviewInput::Key(ReviewKey::Bottom));
        let text = screen(&state, 100, 40).join("\n");
        assert!(text.contains("\u{203a} M  f59.rs"), "{text}");
        assert!(!text.contains("f00.rs"), "{text}");
    }

    #[test]
    fn branch_scope_names_its_base_and_empty_states() {
        let mut state = state_with(vec![row("a", FileStatus::Modified)]);
        let _ = state.update(ReviewInput::Key(ReviewKey::Scope));
        let _ = state.update(ReviewInput::Listed {
            scope: Scope::Branch,
            result: Ok(listing(vec![], true)),
        });
        let lines = screen(&state, 100, 30);
        assert!(lines[0].contains("\u{2191}3 \u{2193}1"), "{}", lines[0]);
        assert_eq!(
            lines[1].trim_end(),
            "Branch changes since 0123456 (origin/main) \u{b7} read-only"
        );
        assert!(
            lines
                .join("\n")
                .contains("No commits on feature since 0123456."),
            "{lines:?}"
        );
        let mut baseless = listing(vec![], true);
        baseless.base = None;
        let _ = state.update(ReviewInput::Listed {
            scope: Scope::Branch,
            result: Ok(baseless),
        });
        let text = screen(&state, 100, 30).join("\n");
        assert!(text.contains("No base to compare with: origin has no default branch here."));
    }

    #[test]
    fn the_editor_shows_warnings_text_and_a_caret() {
        let mut files = vec![row("a", FileStatus::Modified)];
        files[0].staged = true;
        let mut rows = listing(files, false);
        rows.hooks = 1;
        let (mut state, _) = ReviewState::open(target(), 1.0);
        let _ = state.update(ReviewInput::Listed {
            scope: Scope::Uncommitted,
            result: Ok(rows),
        });
        let _ = state.update(ReviewInput::SessionWorking(true));
        let _ = state.update(ReviewInput::Key(ReviewKey::Commit));
        for c in "feat: x".chars() {
            let _ = state.update(ReviewInput::Key(ReviewKey::Char(c)));
        }
        let _ = state.update(ReviewInput::Key(ReviewKey::Newline));
        let _ = state.update(ReviewInput::Paste("a very long line ".repeat(8)));
        let text = screen(&state, 80, 20).join("\n");
        assert!(text.contains("Commit 1 staged file on feature"), "{text}");
        assert!(
            text.contains("Hooks: 1 active (they run as in your shell)."),
            "{text}"
        );
        assert!(text.contains("feat: x"), "{text}");
        assert!(text.contains("a very long line"), "{text}");
        let _ = state.update(ReviewInput::Key(ReviewKey::Submit));
        let _ = state.update(ReviewInput::ActionDone {
            action: GitAction::Push,
            result: Err("Push failed: no".to_owned()),
        });
        assert!(
            screen(&state, 80, 20)
                .join("\n")
                .contains("Push failed: no")
        );
    }

    #[test]
    fn a_pull_request_label_and_decision_show_in_the_header() {
        use talaria_core::review::ReviewDecision;
        let state = state_with(vec![row("a", FileStatus::Modified)]);
        let mut view = state.view();
        view.pr = Some(PrLabel {
            text: "#7 draft \u{2713}".to_owned(),
            tone: LabelTone::Success,
        });
        view.review = Some(ReviewDecision::ChangesRequested);
        let area = Rect::new(0, 0, 120, 30);
        let mut buf = Buffer::empty(area);
        draw_review(&view, &ToolTheme::default(), area, &mut buf);
        let line = |y: u16| (0..120).map(|x| buf[(x, y)].symbol()).collect::<String>();
        assert!(
            line(0).trim_end().ends_with("#7 draft \u{2713}"),
            "{}",
            line(0)
        );
        assert!(line(1).contains("review: changes requested"), "{}", line(1));
    }

    #[test]
    fn review_editor_hint_follows_rebindings_and_keeps_escape_visible() {
        let state = state_with(vec![row("a", FileStatus::Modified)]);
        let area = Rect::new(0, 0, 60, 18);
        let (keys, notices) = KeyMap::from_entries(&std::collections::BTreeMap::from([(
            "review_open_file".to_owned(),
            vec!["f12".to_owned()],
        )]));
        assert!(notices.is_empty());
        let mut buffer = Buffer::empty(area);
        draw_editable_review(
            &state.view(),
            &ToolTheme::default(),
            area,
            &mut buffer,
            &ViewStyles::default(),
            &keys,
        );
        let hints = (0..area.width)
            .map(|x| buffer[(x, area.bottom() - 1)].symbol())
            .collect::<String>();
        assert!(
            hints.contains("F12 edit") && hints.contains("Esc close"),
            "{hints}"
        );
        assert!(!screen(&state, 60, 18).last().unwrap().contains("edit"));
    }

    #[test]
    fn review_editor_keeps_a_wrapped_addition_under_the_cursor() {
        let mut state = state_with(vec![row("a", FileStatus::Modified)]);
        state.update(ReviewInput::DiffLoaded {
            path: "a".to_owned(),
            scope: Scope::Uncommitted,
            result: Ok(format!(
                "@@ -10,3 +10,5 @@\n before\n+{}\n after\n+second\n trailing\n",
                "x".repeat(120)
            )),
        });
        state.update(ReviewInput::Key(ReviewKey::ShowDiff));
        let area = Rect::new(0, 0, 60, 18);
        for line in [11, 11, 11, 11, 13] {
            let view = state.view();
            let skipped = review_editor_offset(&view, &ToolTheme::default(), area);
            assert_eq!(view.editor_file(skipped), Ok(("a", line)));
            state.update(ReviewInput::Key(ReviewKey::Down));
        }
    }

    #[test]
    fn a_diff_scrolls_and_notes_follow_the_rows() {
        let mut state = state_with(vec![row("a", FileStatus::Modified)]);
        let _ = state.update(ReviewInput::DiffLoaded {
            path: "a".to_owned(),
            scope: Scope::Uncommitted,
            result: Ok("Binary files a/a and b/a differ\n".to_owned()),
        });
        let text = screen(&state, 100, 30).join("\n");
        assert!(text.contains("Binary files a/a and b/a differ"), "{text}");
        let _ = state.update(ReviewInput::DiffLoaded {
            path: "a".to_owned(),
            scope: Scope::Uncommitted,
            result: Ok(format!("@@ -1,40 +1,40 @@\n{}", " row\n".repeat(40))),
        });
        let _ = state.update(ReviewInput::Key(ReviewKey::PageDown));
        let _ = state.update(ReviewInput::Key(ReviewKey::PageDown));
        let text = screen(&state, 100, 30).join("\n");
        assert!(text.contains("row"), "{text}");
    }
}
