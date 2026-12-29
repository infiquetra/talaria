//! The list part of the fleet overlay: header text, columns, group headers and rows.
//!
//! Column priority, highest first: the session title, the activity, the age, the folder and
//! branch, the profile, the model, the cost, the pull-request label, and the time since the
//! last activity. A column shows from its own least width. Once a folder or the time since
//! the last activity is on the screen, the lowest-priority columns give way one at a time
//! until the title has its full width and the activity its least width; the profile and the
//! folder stay, and only then does the title shrink. Below 100 columns the folder and branch
//! take the model's place. A list in which no row has a folder or a last activity keeps the
//! columns it had before those two existed.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use std::collections::BTreeMap;

use ratatui::style::Style;
use talaria_core::directory::rows::{RowKey, format_age};
use talaria_core::fleet::{FleetRow, ProfileStatus, RowState, RunRow};
use talaria_core::fleet_view::detail::{
    IDLE, WORKING, last_active_age, quiet_mark, running_children, short_model,
};
use talaria_core::fleet_view::{
    FleetViewState, ProfileFilter, VisibleGroup, glyph, title_or_untitled,
};
use talaria_core::review::PrLabel;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::FleetTheme;
use crate::history::{grapheme_width, sanitize};

/// Width of the cursor mark and of the glyph.
const MARK_WIDTH: usize = 1;
/// Width of the title column.
const TITLE_WIDTH: usize = 28;
/// Width of the profile column.
const PROFILE_WIDTH: usize = 12;
/// Width the model column starts with.
const MODEL_WIDTH: usize = 18;
/// Maximum model width when the activity column has room to give.
const MAX_MODEL_WIDTH: usize = 42;
const MIN_ACTIVITY_WIDTH: usize = 14;
/// Width of the pull-request column.
const PR_WIDTH: usize = 14;
/// Width of the age column.
const AGE_WIDTH: usize = 4;
/// Width of the cost column.
const COST_WIDTH: usize = 7;
/// The profile column needs this many columns.
const PROFILE_MIN_WIDTH: u16 = 80;
/// The model column needs this many columns.
const MODEL_MIN_WIDTH: u16 = 72;
/// The pull-request column needs this many columns.
const PR_MIN_WIDTH: u16 = 110;
/// The cost column needs this many columns.
const COST_MIN_WIDTH: u16 = 100;
/// The widest the folder and branch column gets.
const FOLDER_WIDTH: usize = 22;
/// The narrowest the folder and branch column gets: its heading.
const FOLDER_FLOOR: usize = 6;
/// The folder and branch column needs this many columns.
const FOLDER_MIN_WIDTH: u16 = 72;
/// Beside the folder and branch, the model column needs this many columns.
const MODEL_BESIDE_FOLDER_MIN_WIDTH: u16 = 100;
/// Width of the column for the time since the last activity.
const QUIET_WIDTH: usize = 5;
/// The column for the time since the last activity needs this many columns.
const QUIET_MIN_WIDTH: u16 = 120;
/// What cuts the front of a folder.
const FOLDER_CUT: &str = "\u{2026}/";
/// Between two parts of the activity cell.
const PART: &str = " \u{b7} ";
/// Between two columns.
const GAP: &str = "  ";
/// The fewest columns a shrunk title keeps.
const TITLE_FLOOR: usize = 8;
/// The most lines of profiles that are not listed before they are summed up.
const MAX_UNLISTED: usize = 2;

pub(super) fn columns_of(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// The text cut to `width` columns: the longest prefix of whole graphemes that fits in
/// `width - 1` columns, then the ellipsis. Hermes text is made printable first. With `pad`,
/// text that fits is padded with spaces to `width`.
pub(super) fn cut(text: &str, width: usize, pad: bool) -> String {
    let clean = sanitize(text);
    let used = columns_of(&clean);
    if used <= width {
        let mut out = clean.into_owned();
        if pad {
            out.push_str(&" ".repeat(width - used));
        }
        return out;
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut taken = 0;
    for grapheme in clean.graphemes(true) {
        let step = usize::from(grapheme_width(grapheme));
        if taken + step > width - 1 {
            break;
        }
        out.push_str(grapheme);
        taken += step;
    }
    out.push('\u{2026}');
    if pad {
        out.push_str(&" ".repeat(width.saturating_sub(taken + 1)));
    }
    out
}

/// The end of the text that fits in `width` columns, with an ellipsis in front when the start
/// was cut, and the columns it takes.
pub(super) fn cut_tail(text: &str, width: usize) -> (String, usize) {
    let used = columns_of(text);
    if used <= width {
        return (text.to_owned(), used);
    }
    let mut kept: Vec<&str> = Vec::new();
    let mut taken = 1;
    for grapheme in text.graphemes(true).rev() {
        let step = usize::from(grapheme_width(grapheme));
        if taken + step > width {
            break;
        }
        kept.push(grapheme);
        taken += step;
    }
    kept.reverse();
    (format!("\u{2026}{}", kept.concat()), taken)
}

/// The text broken at spaces into lines of at most `width` columns.
pub(super) fn wrap_words(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if columns_of(line) + 1 + columns_of(word) <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

/// Write `text` at `x`, `y`, no wider than `width` columns.
pub(super) fn draw_text(buf: &mut Buffer, x: u16, y: u16, text: &str, width: usize, style: Style) {
    buf.set_stringn(x, y, text, width, style);
}

/// The header line, and the link note with its column offset when there is room for it.
pub(super) struct Header {
    pub(super) left: String,
    pub(super) note: Option<(u16, String)>,
}

/// How many rows are in each state that has any, in list order. Idle rows are not counted:
/// they are what is left.
fn state_counts(state: &FleetViewState) -> String {
    [
        (RowState::NeedsYou, "needs you"),
        (RowState::Working, "working"),
        (RowState::Failed, "failed"),
        (RowState::Done, "done"),
    ]
    .into_iter()
    .filter_map(|(group, word)| match state.state_count(group) {
        0 => None,
        count => Some(format!(" \u{b7} {count} {word}")),
    })
    .collect()
}

/// The header. The counts by state are the first thing to go: they leave when the line does
/// not fit with them, before the link note or the warning count does.
pub(super) fn header_text(state: &FleetViewState, width: usize) -> Header {
    let sessions = format!("Fleet \u{b7} {} sessions", state.row_count());
    let mut filters = String::new();
    if let ProfileFilter::One(profile) = state.profile_filter() {
        filters.push_str(&format!(" \u{b7} profile {}", sanitize(profile)));
    }
    if !state.filter_text().is_empty() {
        filters.push_str(&format!(
            " \u{b7} filter \"{}\"",
            sanitize(state.filter_text())
        ));
    }
    let counted = format!("{sessions}{}{filters}", state_counts(state));
    let plain = format!("{sessions}{filters}");
    let note = match state.warning_count() {
        0 => state.link_note().map(|note| sanitize(note).into_owned()),
        1 => Some("1 warning".to_owned()),
        count => Some(format!("{count} warnings")),
    };
    if let Some(note) = note {
        let beside = |left: &String| columns_of(left) + columns_of(&note) < width;
        if let Some(left) = [&counted, &plain].into_iter().find(|left| beside(left)) {
            let at = u16::try_from(width - columns_of(&note)).unwrap_or(0);
            return Header {
                left: left.clone(),
                note: Some((at, note)),
            };
        }
    }
    let left = if columns_of(&counted) <= width {
        counted
    } else {
        plain
    };
    Header {
        left: cut(&left, width, false),
        note: None,
    }
}

/// One line for each profile that is not listed, at most two, then a summary line.
pub(super) fn not_listed_lines(profiles: &[(String, ProfileStatus)]) -> Vec<String> {
    let mut lines: Vec<String> = profiles
        .iter()
        .filter_map(|(name, status)| {
            let reason = match status {
                ProfileStatus::Listed { .. } | ProfileStatus::Loading => return None,
                ProfileStatus::Failed { reason } | ProfileStatus::Parked { reason } => {
                    sanitize(reason).into_owned()
                }
                ProfileStatus::OutOfScope => "out of scope".to_owned(),
            };
            Some(format!("not listed: {} ({reason})", sanitize(name)))
        })
        .collect();
    if lines.len() > MAX_UNLISTED {
        let extra = lines.len() - MAX_UNLISTED;
        lines.truncate(MAX_UNLISTED);
        lines.push(format!("\u{2026} and {extra} more profiles not listed"));
    }
    lines
}

/// The columns a width allows.
pub(super) struct Columns {
    width: u16,
    profile: bool,
    /// The folder and branch column and its width.
    folder: Option<usize>,
    model: Option<usize>,
    pr: bool,
    cost: bool,
    /// The time since the last activity.
    quiet: bool,
    title: usize,
    detail: usize,
}

impl Columns {
    pub(super) fn new(
        groups: &[VisibleGroup<'_>],
        labels: &BTreeMap<RowKey, PrLabel>,
        width: u16,
    ) -> Self {
        let mut profiles: Vec<&str> = groups
            .iter()
            .flat_map(|group| group.rows.iter().map(|(row, _)| row.key.profile.as_str()))
            .collect();
        profiles.sort_unstable();
        profiles.dedup();
        let profile = width >= PROFILE_MIN_WIDTH && profiles.len() > 1;
        let rows = || groups.iter().flat_map(|group| group.rows.iter());
        let folder = (width >= FOLDER_MIN_WIDTH)
            .then(|| {
                rows()
                    .map(|(row, _)| columns_of(&folder_text(row)))
                    .max()
                    .filter(|widest| *widest > 0)
            })
            .flatten()
            .map(|widest| widest.clamp(FOLDER_FLOOR, FOLDER_WIDTH));
        let mut model = width >= MODEL_MIN_WIDTH
            && (!profile || width >= 90)
            && (folder.is_none() || width >= MODEL_BESIDE_FOLDER_MIN_WIDTH);
        let mut pr = width >= PR_MIN_WIDTH && rows().any(|(row, _)| labels.contains_key(&row.key));
        let mut cost = width >= COST_MIN_WIDTH;
        let mut quiet =
            width >= QUIET_MIN_WIDTH && rows().any(|(row, _)| row.context.last_active_at.is_some());
        let room_for = |model: bool, pr: bool, cost: bool, quiet: bool| {
            let count = 5
                + usize::from(profile)
                + usize::from(folder.is_some())
                + usize::from(model)
                + usize::from(pr)
                + usize::from(cost)
                + usize::from(quiet);
            let others = 2 * MARK_WIDTH
                + AGE_WIDTH
                + if profile { PROFILE_WIDTH } else { 0 }
                + folder.unwrap_or(0)
                + if model { MODEL_WIDTH } else { 0 }
                + if pr { PR_WIDTH } else { 0 }
                + if cost { COST_WIDTH } else { 0 }
                + if quiet { QUIET_WIDTH } else { 0 }
                + (count - 1) * GAP.len();
            usize::from(width).saturating_sub(others)
        };
        // A list without a folder or a last activity keeps the split it always had.
        let placed = folder.is_some() || quiet;
        if placed {
            // Lowest priority first: what gives way before the title shrinks.
            for drop in 0..4 {
                if room_for(model, pr, cost, quiet) >= TITLE_WIDTH + MIN_ACTIVITY_WIDTH {
                    break;
                }
                match drop {
                    0 => quiet = false,
                    1 => pr = false,
                    2 => cost = false,
                    _ => model = false,
                }
            }
        }
        let room = room_for(model, pr, cost, quiet);
        let title = if placed {
            room.saturating_sub(MIN_ACTIVITY_WIDTH)
                .clamp(TITLE_FLOOR.min(room), TITLE_WIDTH)
        } else {
            TITLE_WIDTH.min(room.max(TITLE_FLOOR))
        };
        let detail = room.saturating_sub(title);
        let extra_model = if model && detail > MIN_ACTIVITY_WIDTH {
            groups
                .iter()
                .flat_map(|group| group.rows.iter())
                .filter_map(|(row, _)| row.model.as_deref())
                .map(|model| columns_of(&sanitize(short_model(model))))
                .max()
                .unwrap_or(0)
                .min(MAX_MODEL_WIDTH)
                .saturating_sub(MODEL_WIDTH)
                .min(detail - MIN_ACTIVITY_WIDTH)
        } else {
            0
        };
        Self {
            width,
            profile,
            folder,
            model: model.then_some(MODEL_WIDTH + extra_model),
            pr,
            cost,
            quiet,
            title,
            detail: detail - extra_model,
        }
    }

    pub(super) fn headings(&self) -> String {
        let mut parts = vec![
            " ".to_owned(),
            " ".to_owned(),
            cut("Session", self.title, true),
        ];
        if self.profile {
            parts.push(cut("Profile", PROFILE_WIDTH, true));
        }
        if let Some(width) = self.folder {
            parts.push(cut("Folder", width, true));
        }
        if let Some(width) = self.model {
            parts.push(cut("Model", width, true));
        }
        if self.pr {
            parts.push(cut("PR", PR_WIDTH, true));
        }
        parts.push(cut(
            if self.detail >= 8 { "Activity" } else { "" },
            self.detail,
            true,
        ));
        if self.quiet {
            parts.push(cut("Quiet", QUIET_WIDTH, true));
        }
        parts.push(cut("Age", AGE_WIDTH, true));
        if self.cost {
            parts.push(cut("Cost", COST_WIDTH, true));
        }
        parts.join(GAP)
    }
}

/// One line of the list before it is drawn.
pub(super) enum BodyLine<'a> {
    Group(RowState, usize),
    Row(&'a FleetRow, &'a str),
    WorkflowGroup(usize),
    Workflow(&'a RunRow, bool),
    Empty(String),
}

fn group_name(state: RowState) -> &'static str {
    match state {
        RowState::NeedsYou => "NEEDS YOU",
        RowState::Working => "WORKING",
        RowState::Failed => "FAILED",
        RowState::Done => "DONE",
        RowState::Idle => "IDLE",
    }
}

/// The list, and the place of the cursor row in it.
pub(super) fn body_lines<'a>(
    state: &'a FleetViewState,
    groups: &'a [VisibleGroup<'a>],
    view_open: Option<&str>,
) -> (Vec<BodyLine<'a>>, Option<usize>) {
    let mut lines = Vec::new();
    let mut cursor = None;
    for group in groups {
        lines.push(BodyLine::Group(group.state, group.rows.len()));
        for (row, detail) in &group.rows {
            if state.cursor() == Some(&row.key) {
                cursor = Some(lines.len());
            }
            lines.push(BodyLine::Row(row, detail));
        }
    }
    let runs: Vec<_> = state.visible_runs().collect();
    if !runs.is_empty() {
        let selected = state.selected_run().map(|run| run.run_id.as_str());
        lines.push(BodyLine::WorkflowGroup(runs.len()));
        for run in runs {
            let on_cursor = selected == Some(run.run_id.as_str());
            if on_cursor {
                cursor = Some(lines.len());
            }
            lines.push(BodyLine::Workflow(run, on_cursor));
        }
    } else if groups.is_empty() {
        lines.push(BodyLine::Empty(empty_text(state)));
        if state.filter_text().is_empty() && matches!(state.profile_filter(), ProfileFilter::All) {
            let mut start = String::from("talaria --bg \"<prompt>\"");
            if let Some(key) = view_open {
                start.push_str(&format!(" · {} fleet", sanitize(key)));
            }
            lines.push(BodyLine::Empty(start));
        }
    }
    (lines, cursor)
}

fn empty_text(state: &FleetViewState) -> String {
    if !state.filter_text().is_empty() {
        return format!(
            "No sessions match \"{}\". Change the filter or press Esc to clear it.",
            sanitize(state.filter_text())
        );
    }
    match state.profile_filter() {
        ProfileFilter::One(profile) => {
            format!("No live sessions in profile {}.", sanitize(profile))
        }
        ProfileFilter::All => "No live sessions in the served profiles.".to_owned(),
    }
}

/// Draw one list line at `x`, `y`.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_body_line(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    line: &BodyLine<'_>,
    columns: &Columns,
    cursor: Option<&RowKey>,
    state: &FleetViewState,
    labels: &BTreeMap<RowKey, PrLabel>,
    theme: &FleetTheme,
) {
    let width = usize::from(columns.width);
    match line {
        BodyLine::Group(group, count) => {
            let text = format!("{} ({count})", group_name(*group));
            draw_text(buf, x, y, &text, width, theme.group);
        }
        BodyLine::WorkflowGroup(count) => {
            let text = format!("WORKFLOWS ({count})");
            draw_text(buf, x, y, &text, width, theme.group);
        }
        BodyLine::Workflow(run, on_cursor) => {
            let mut style = match (run.status.as_str(), run.parked) {
                ("unreadable", _) => theme.failed,
                (_, 1..) | ("parked", _) => theme.needs_you,
                ("running" | "starting", _) if !run.paused => theme.working,
                _ => theme.idle,
            };
            if *on_cursor {
                style = style.patch(theme.cursor);
                buf.set_style(Rect::new(x, y, columns.width, 1), style);
            }
            let text = workflow_text(run, *on_cursor, width);
            draw_text(buf, x, y, &text, width, style);
        }
        BodyLine::Empty(text) => {
            draw_text(buf, x, y, &cut(text, width, false), width, theme.notice)
        }
        BodyLine::Row(row, detail) => {
            let on_cursor = cursor == Some(&row.key);
            let mut style = theme.row_style(row.state, row.stale);
            if on_cursor {
                style = style.patch(theme.cursor);
                buf.set_style(Rect::new(x, y, columns.width, 1), style);
            }
            let label = labels.get(&row.key);
            let RowText {
                text,
                pr_at,
                quiet_mark,
            } = row_text(row, detail, columns, on_cursor, state, label);
            draw_text(buf, x, y, &text, width, style);
            // The quiet mark keeps its text and takes the muted tone, unless the cursor is on it.
            if let (Some((at, cells)), false) = (quiet_mark, on_cursor) {
                let at = x.saturating_add(u16::try_from(at).unwrap_or(u16::MAX));
                let cells = u16::try_from(cells).unwrap_or(0);
                let mark =
                    Rect::new(at, y, cells, 1).intersection(Rect::new(x, y, columns.width, 1));
                buf.set_style(mark, style.patch(theme.muted));
            }
            // The label is drawn over its blank cell so that its tone can differ from the row's.
            if let (Some(at), Some(label)) = (pr_at, label) {
                let at = u16::try_from(at).unwrap_or(u16::MAX);
                let cell = if on_cursor {
                    style
                } else {
                    style.patch(theme.label_style(label.tone))
                };
                let text = cut(&label.text, PR_WIDTH, true);
                draw_text(buf, x.saturating_add(at), y, &text, PR_WIDTH, cell);
            }
        }
    }
}

fn workflow_text(run: &RunRow, on_cursor: bool, width: usize) -> String {
    let status = run.status.replace('_', " ");
    let paused = if run.paused { " · paused" } else { "" };
    let mut detail = format!(
        "{}{paused} · {}/{} agents · {} parked",
        sanitize(&status),
        run.agents_finished,
        run.agents_total_known,
        run.parked,
    );
    let tokens = run
        .tokens_spent
        .map_or_else(|| "–".into(), |tokens| tokens.to_string());
    detail.push_str(&format!(" · {tokens} tokens"));
    let mark = if on_cursor { "›  " } else { "   " };
    let title_width = width
        .saturating_sub(columns_of(mark) + columns_of(PART) + columns_of(&detail))
        .max(TITLE_FLOOR);
    let name = cut(&run.name, title_width, false);
    cut(&format!("{mark}{name}{PART}{detail}"), width, false)
}

/// One row before it is drawn.
struct RowText {
    text: String,
    /// The column the pull-request cell starts at, when that column is shown.
    pr_at: Option<usize>,
    /// The column the quiet mark starts at and the columns it takes, when the row has one.
    quiet_mark: Option<(usize, usize)>,
}

/// The folder, then the branch in brackets, as the status line writes them. Either may be
/// missing; the text is empty when both are. Not cut.
fn folder_text(row: &FleetRow) -> String {
    let folder = row.context.folder.as_deref().map(sanitize);
    let branch = row.context.git_branch.as_deref().map(sanitize);
    match (folder, branch) {
        (Some(folder), Some(branch)) => format!("{folder} ({branch})"),
        (Some(folder), None) => folder.into_owned(),
        (None, Some(branch)) => format!("({branch})"),
        (None, None) => String::new(),
    }
}

/// The folder cut to `width` columns by keeping its last whole parts behind `…/`.
fn short_folder(folder: &str, width: usize) -> String {
    if columns_of(folder) <= width {
        return folder.to_owned();
    }
    let budget = width.saturating_sub(columns_of(FOLDER_CUT));
    let parts: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    let Some((last, rest)) = parts.split_last() else {
        return cut(folder, width, false);
    };
    if columns_of(last) > budget {
        return cut(
            &format!("{FOLDER_CUT}{}", cut(last, budget, false)),
            width,
            false,
        );
    }
    let mut kept = vec![*last];
    let mut used = columns_of(last);
    for part in rest.iter().rev() {
        let next = used + 1 + columns_of(part);
        if next > budget {
            break;
        }
        used = next;
        kept.push(part);
    }
    kept.reverse();
    format!("{FOLDER_CUT}{}", kept.join("/"))
}

/// The folder and branch cell. When both do not fit, the branch keeps at most half of the
/// cell and the folder keeps its last parts in the rest.
fn folder_cell(row: &FleetRow, width: usize) -> String {
    let whole = folder_text(row);
    if columns_of(&whole) <= width {
        return cut(&whole, width, true);
    }
    let folder = row.context.folder.as_deref().map(sanitize);
    let branch = row.context.git_branch.as_deref().map(sanitize);
    let text = match (folder, branch) {
        (Some(folder), Some(branch)) => {
            // Three columns go to the space and the two brackets.
            let branch = cut(&branch, width.saturating_sub(3) / 2, false);
            let room = width.saturating_sub(3 + columns_of(&branch));
            format!("{} ({branch})", short_folder(&folder, room))
        }
        (Some(folder), None) => short_folder(&folder, width),
        _ => whole,
    };
    cut(&text, width, true)
}

/// The activity cell: the quiet mark, the row's detail, what it still has running and its last
/// reply, and the columns the quiet mark takes at the front. The plain words `working` and
/// `idle` leave when there is something more to say; a row that needs an answer shows no reply.
fn activity_text(row: &FleetRow, detail: &str, now: f64) -> (String, usize) {
    let mark = quiet_mark(row, now);
    let mut more = running_children(row);
    if row.state != RowState::NeedsYou
        && let Some(reply) = row
            .context
            .last_reply
            .as_deref()
            .filter(|reply| !reply.is_empty())
    {
        more.push(reply.to_owned());
    }
    let plain = detail == WORKING || detail == IDLE;
    let mut parts: Vec<String> = Vec::new();
    let mark_columns = mark.as_deref().map_or(0, columns_of);
    parts.extend(mark);
    if !plain || (parts.is_empty() && more.is_empty()) {
        parts.push(detail.to_owned());
    }
    parts.extend(more);
    (parts.join(PART), mark_columns)
}

/// The row's text, and where its pull-request cell and its quiet mark are.
fn row_text(
    row: &FleetRow,
    detail: &str,
    columns: &Columns,
    on_cursor: bool,
    state: &FleetViewState,
    label: Option<&PrLabel>,
) -> RowText {
    let mut parts = vec![
        if on_cursor { "\u{203a}" } else { " " }.to_owned(),
        glyph(row.state).to_string(),
        title_cell(row, columns.title, state),
    ];
    if columns.profile {
        parts.push(cut(&row.key.profile, PROFILE_WIDTH, true));
    }
    if let Some(width) = columns.folder {
        parts.push(folder_cell(row, width));
    }
    if let Some(width) = columns.model {
        let model = row
            .model
            .as_deref()
            .filter(|model| !model.is_empty())
            .map_or("-", short_model);
        parts.push(model_cell(model, width));
    }
    let mut pr_at = None;
    if columns.pr {
        pr_at = Some(columns_of(&parts.join(GAP)) + GAP.len());
        parts.push(cut(
            label.map_or("", |label| label.text.as_str()),
            PR_WIDTH,
            true,
        ));
    }
    let (activity, mark_columns) = activity_text(row, detail, state.now());
    let quiet_mark = (mark_columns > 0).then(|| {
        (
            columns_of(&parts.join(GAP)) + GAP.len(),
            mark_columns.min(columns.detail),
        )
    });
    parts.push(cut(&activity, columns.detail, true));
    if columns.quiet {
        let quiet = last_active_age(row, state.now()).unwrap_or_default();
        parts.push(cut(&quiet, QUIET_WIDTH, true));
    }
    parts.push(cut(
        &format_age(Some(row.state_since), state.now()),
        AGE_WIDTH,
        true,
    ));
    if columns.cost {
        let cost = row
            .cost_usd
            .map(|value| format!("${value:.2}"))
            .or_else(|| row.context.cost_included.then(|| "incl.".to_owned()))
            .unwrap_or_default();
        parts.push(cut(&cost, COST_WIDTH, true));
    }
    RowText {
        text: parts.join(GAP),
        pr_at,
        quiet_mark,
    }
}

fn model_cell(model: &str, width: usize) -> String {
    let clean = sanitize(model);
    if columns_of(&clean) <= width {
        return cut(&clean, width, true);
    }
    let tail_width = width / 2 + 1;
    let prefix = cut(&clean, width - tail_width + 1, false);
    let (tail, _) = cut_tail(&clean, tail_width);
    let prefix = prefix.strip_suffix('…').unwrap_or(&prefix);
    cut(&format!("{prefix}{tail}"), width, true)
}

/// The title with its marker, cut so that the marker stays.
fn title_cell(row: &FleetRow, width: usize, state: &FleetViewState) -> String {
    let suffix = if row.foreground || state.foreground() == Some(&row.key) {
        " (here)"
    } else if row.gone {
        " (ended)"
    } else if row.unlisted {
        " (hidden)"
    } else {
        ""
    };
    let title = sanitize(&title_or_untitled(row)).into_owned();
    if columns_of(&title) + suffix.len() <= width {
        return cut(&format!("{title}{suffix}"), width, true);
    }
    if suffix.len() < width {
        let kept = cut(&title, width - suffix.len(), false);
        return cut(&format!("{kept}{suffix}"), width, true);
    }
    cut(&title, width, true)
}
