//! The live subagent dock and shared row styles.
use super::{
    AgentClock,
    labels::{GoalLabels, task_labels},
};
use crate::{checklist::cut_to_width, history::sanitize, live::LiveSection};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    text::{Line, Span},
};
use talaria_core::subagents::{
    Activity, ActivityKind, RowState, Spawning, SubagentCounts, SubagentRow, SubagentTree, TreeRow,
};
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Debug)]
pub struct SubagentStyle {
    pub header: Style,
    pub hint: Style,
    pub model: Style,
    pub task: Style,
    pub running: Style,
    pub queued: Style,
    pub completed: Style,
    pub failed: Style,
    pub interrupted: Style,
    pub gone: Style,
}
impl Default for SubagentStyle {
    fn default() -> Self {
        crate::theme::legacy::subagent_style()
    }
}
impl SubagentStyle {
    pub fn plain() -> Self {
        Self {
            running: Style::new(),
            completed: Style::new(),
            failed: Style::new(),
            interrupted: Style::new(),
            ..Self::default()
        }
    }
    pub(super) fn state(&self, state: RowState) -> Style {
        match state {
            RowState::Running => self.running,
            RowState::Queued => self.queued,
            RowState::Completed => self.completed,
            RowState::Failed(_) => self.failed,
            RowState::Interrupted => self.interrupted,
            RowState::Gone => self.gone,
        }
    }
}
pub(super) fn literal(text: &str) -> String {
    let mut output = String::new();
    let mut separator = false;
    for c in text.chars() {
        if matches!(c, '\r' | '\n' | '\t') {
            if !separator {
                output.push(' ');
            }
            separator = true;
        } else {
            output.push(c);
            separator = false;
        }
    }
    sanitize(&output).into_owned()
}
/// Protect the effort label when a long model name has to be shortened.
pub(super) fn route_label(row: &SubagentRow, width: u16) -> String {
    let model = literal(row.model.as_deref().unwrap_or("model ?"));
    let effort = literal(row.effort.as_deref().unwrap_or("?"));
    let suffix = format!(" · effort {effort}");
    let model_cols = usize::from(width).saturating_sub(suffix.width());
    let model = cut_to_width(&model, model_cols as u16);
    cut_to_width(&format!("{model}{suffix}"), width)
}
/// Hermes sends one progress line per five tool calls, worded `🔀 [set 1 · 3/10] terminal, read_file`.
/// It repeats tool events that already arrived, so it is not the line to show first.
fn is_batch_progress(entry: &Activity) -> bool {
    entry.kind == ActivityKind::Progress && entry.text.trim_start().starts_with('🔀')
}
/// An activity line without Hermes's batch marker: no leading symbol and no `[set 1 · 3/10]` tag.
pub(super) fn clean_activity(entry: &Activity) -> String {
    let text = literal(&entry.text);
    if entry.kind != ActivityKind::Progress {
        return text;
    }
    let mut rest = text.trim_start();
    if let Some(after) = rest.strip_prefix('🔀') {
        rest = after.trim_start();
    }
    if let Some(tag) = rest.strip_prefix('[')
        && let Some((_, after)) = tag.split_once(']')
    {
        rest = after.trim_start();
    }
    rest.to_owned()
}
/// What the child is doing now: the newest tool, thinking or summary line.
/// Batched progress counts only when nothing else has arrived, with its marker removed.
pub(super) fn activity(row: &SubagentRow) -> String {
    if row.stop_requested {
        return "stopping".into();
    }
    row.activity
        .iter()
        .rev()
        .find(|a| !is_batch_progress(a))
        .or_else(|| row.activity.back())
        .map(clean_activity)
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| {
            if row.state == RowState::Queued {
                "queued"
            } else {
                "starting"
            }
            .into()
        })
}
pub struct SubagentDock<'a> {
    tree: &'a SubagentTree,
    counts: SubagentCounts,
    spawning: Spawning,
    open_hint: Option<&'a str>,
    style: &'a SubagentStyle,
    max_rows: u16,
    terminal_rows: u16,
    clock: AgentClock,
    rows: std::cell::OnceCell<DockRows>,
}
/// The rows the dock draws under its header, split by delegation.
struct DockRows {
    /// True while two or more delegations run: each group then has a heading, and its rows
    /// indent under it.
    grouped: bool,
    groups: Vec<DockGroup>,
}
/// One delegation's visible rows: a heading or shared-task caption, then one row per child.
struct DockGroup {
    heading: Option<String>,
    rows: Vec<TreeRow>,
    labels: Vec<String>,
}
impl DockRows {
    /// Columns before a top-level row's glyph.
    fn indent(&self) -> usize {
        if self.grouped { 4 } else { 2 }
    }
    /// Lines under the header: each heading, then one or two lines per row.
    fn height(&self, lines_per_row: u16) -> u16 {
        self.groups.iter().fold(0u16, |height, group| {
            height
                .saturating_add(u16::from(group.heading.is_some()))
                .saturating_add((group.rows.len() as u16).saturating_mul(lines_per_row))
        })
    }
}
impl<'a> SubagentDock<'a> {
    /// Use resolved styles for the existing dock projection.
    pub fn render_with_style(&self, area: Rect, buf: &mut Buffer, style: &SubagentStyle) {
        SubagentDock {
            style,
            rows: Default::default(),
            ..*self
        }
        .render(area, buf);
    }
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tree: &'a SubagentTree,
        counts: SubagentCounts,
        _key_label: Option<&'a str>,
        spawning: Spawning,
        open_hint: Option<&'a str>,
        style: &'a SubagentStyle,
        max_rows: u16,
        terminal_rows: u16,
    ) -> Self {
        Self {
            tree,
            counts,
            spawning,
            open_hint,
            style,
            max_rows,
            terminal_rows,
            clock: AgentClock::default(),
            rows: Default::default(),
        }
    }
    pub fn with_clock(mut self, clock: AgentClock) -> Self {
        self.clock = clock;
        self
    }
    /// The visible rows, at most `max_rows`, grouped by delegation while two or more run. One
    /// delegation keeps the plain list under its shared-task caption.
    fn rows(&self) -> &DockRows {
        self.rows.get_or_init(|| {
            let live = self.tree.live_groups();
            let grouped = live.len() > 1;
            let mut budget = usize::from(self.max_rows);
            let mut groups = Vec::new();
            for group in &live {
                if budget == 0 {
                    break;
                }
                let rows: Vec<TreeRow> = group.rows.iter().copied().take(budget).collect();
                budget -= rows.len();
                let goals: Vec<_> = rows
                    .iter()
                    .map(|entry| self.tree.row(entry.index).goal.as_str())
                    .collect();
                let GoalLabels { shared, labels } = task_labels(&goals);
                let heading = match shared {
                    Some(shared) => Some(format!("Task: {shared}")),
                    None => grouped.then(|| group.call_label()),
                };
                groups.push(DockGroup {
                    heading,
                    rows,
                    labels,
                });
            }
            DockRows { grouped, groups }
        })
    }
    /// Only rows which fit in the final viewport can request a frame.
    pub fn wake_after_ms(&self, width: u16, height: u16) -> Option<u64> {
        if self.terminal_rows < 16 || height < 2 || self.counts.live == 0 {
            return None;
        }
        let per_row = if width < 60 { 2 } else { 1 };
        // A row counts once any of its lines fits below the header and the headings before it.
        let mut room = height - 1;
        let mut wake: Option<u64> = None;
        for group in &self.rows().groups {
            room = room.saturating_sub(u16::from(group.heading.is_some()));
            for entry in &group.rows {
                if room == 0 {
                    return wake;
                }
                room = room.saturating_sub(per_row);
                if let Some(next) = self.clock.signal(self.tree.row(entry.index)).wake_ms {
                    wake = Some(wake.map_or(next, |soonest| soonest.min(next)));
                }
            }
        }
        wake
    }
    pub fn lines(&self, width: u16) -> Vec<Line<'static>> {
        if width == 0 || self.max_rows == 0 || self.counts.live == 0 {
            return vec![];
        }
        let mut base = format!(
            "⎇ Subagents · {} running",
            self.counts.live.saturating_sub(self.counts.queued)
        );
        if self.counts.queued > 0 {
            base.push_str(&format!(" · {} queued", self.counts.queued));
        }
        let paused = if matches!(self.spawning, Spawning::Paused(_)) {
            " · spawning paused"
        } else {
            ""
        };
        let hint = self
            .open_hint
            .map(|s| format!(" · {} to open", literal(s)))
            .unwrap_or_default();
        let full = format!("{base}{paused}{hint}");
        let header = if full.width() <= usize::from(width) {
            full
        } else if format!("{base}{paused}").width() <= usize::from(width) {
            format!("{base}{paused}")
        } else {
            base
        };
        let mut lines = vec![Line::styled(
            cut_to_width(&header, width),
            self.style.header,
        )];
        if self.terminal_rows < 16 {
            return lines;
        }
        let found = self.rows();
        for group in &found.groups {
            if let Some(heading) = &group.heading {
                lines.push(Line::styled(
                    cut_to_width(&format!("  {heading}"), width),
                    self.style.hint,
                ));
            }
            for (entry, label) in group.rows.iter().zip(&group.labels) {
                lines.extend(self.row_lines(entry, label, found.indent(), width));
            }
        }
        if self.counts.live > u32::from(self.max_rows) {
            lines.push(Line::styled(
                cut_to_width(
                    &format!("  … +{} more", self.counts.live - u32::from(self.max_rows)),
                    width,
                ),
                self.style.hint,
            ));
        }
        lines
    }
    /// One child: its state, task, route and latest activity, with the route on a second line
    /// under 60 columns. `indent` is the columns before a top-level child's glyph.
    fn row_lines(
        &self,
        entry: &TreeRow,
        label: &str,
        indent: usize,
        width: u16,
    ) -> Vec<Line<'static>> {
        let row = self.tree.row(entry.index);
        let signal = self.clock.signal(row);
        let prefix = format!(
            "{}{} {}  ",
            " ".repeat(indent + 2 * usize::from(entry.depth.min(3))),
            signal.glyph,
            signal.label
        );
        let room = width.saturating_sub(prefix.width() as u16);
        let mut spans = vec![Span::styled(
            cut_to_width(&prefix, width),
            self.style.state(row.state),
        )];
        let stacked = width < 60;
        let route_indent = " ".repeat(indent + 2);
        let route = route_label(
            row,
            if stacked {
                width.saturating_sub(route_indent.width() as u16)
            } else {
                room.saturating_sub(15)
            },
        );
        let job_room = if stacked {
            room
        } else {
            room.saturating_sub(3 + route.width() as u16)
        };
        let task = if label.is_empty() {
            "Untitled task"
        } else {
            label
        };
        let activity_room = if !stacked && !row.activity.is_empty() && job_room >= 34 {
            16
        } else {
            0
        };
        let task = cut_to_width(task, (job_room - activity_room).min(56));
        let mut used = prefix.width() + task.width();
        spans.push(Span::styled(task, self.style.task));
        if !stacked {
            used += 3 + route.width();
            spans.push(Span::styled(" · ", self.style.hint));
            spans.push(Span::styled(route.clone(), self.style.model));
        }
        let remaining = usize::from(width).saturating_sub(used + 3);
        if remaining >= 4 && !row.activity.is_empty() {
            spans.push(Span::styled(" · ", self.style.hint));
            spans.push(Span::styled(
                cut_to_width(&activity(row), remaining as u16),
                self.style.hint,
            ));
        }
        let mut lines = vec![Line::from(spans)];
        if stacked {
            lines.push(Line::styled(
                cut_to_width(&format!("{route_indent}{route}"), width),
                self.style.model,
            ));
        }
        lines
    }
}
impl LiveSection for SubagentDock<'_> {
    fn height(&self, width: u16) -> u16 {
        if width == 0 || self.max_rows == 0 || self.counts.live == 0 {
            return 0;
        }
        if self.terminal_rows < 16 {
            return 1;
        }
        self.rows()
            .height(if width < 60 { 2 } else { 1 })
            .saturating_add(1 + u16::from(self.counts.live > u32::from(self.max_rows)))
    }
    fn render(&self, area: Rect, buf: &mut Buffer) {
        for (y, line) in (0..area.height).zip(self.lines(area.width)) {
            buf.set_line(area.x, area.y + y, &line, area.width);
        }
    }
}
