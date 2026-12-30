//! Full-screen subagent views and finished batch rendering.
use super::{
    AgentClock, SubagentStyle,
    dock::{activity, clean_activity, literal, route_label},
    labels::task_labels,
};
use crate::{
    checklist::cut_to_width,
    chrome,
    history::{sanitize, word_wrapped},
    keys::{Action, KeyMap},
    theme::surfaces::{ViewStyles, tokens as t},
    tool_cell::WrapRows,
};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::Style,
    text::{Line, Span},
};
use std::{borrow::Cow, cell::Cell};
use talaria_app::subagents::{ControlOutcome, SubagentAction, outcome_text};
use talaria_core::command_notice::CommandNotice;
use talaria_core::subagents::transcript::{RowKind, StoredTranscriptRow, Transcript};
use talaria_core::{
    directory::rows::RowKey,
    subagents::{
        Clock, FailKind, FinishedBatch, RowState, Spawning, SubagentRow, SubagentTree, TreeRow,
    },
};
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelMode {
    List,
    Detail,
    Tail,
    Steer,
    ConfirmPause,
}
pub struct PanelHeader {
    pub title: String,
    pub spawning: Spawning,
    pub key_label: Option<String>,
}
pub struct TailView {
    pub text: Option<String>,
    pub truncated: bool,
    pub ever_failed: bool,
}
pub struct AgentsPanel {
    key: RowKey,
    mode: PanelMode,
    previous: PanelMode,
    cursor: usize,
    shown_id: Option<String>,
    scroll: usize,
    follow: bool,
    draft: String,
    flash: Option<String>,
    /// The last flash that is shown whole. It counts while `flash` still says it.
    command: Option<CommandNotice>,
    pending: Option<SubagentAction>,
    close: bool,
    keys: KeyMap,
    style: SubagentStyle,
    spawning: Cell<Spawning>,
    running: Cell<Option<u32>>,
    viewport: Cell<usize>,
    rendered_scroll: Cell<usize>,
    now_ms: u64,
    armed_at: Option<u64>,
    motion: crate::theme::Motion,
    next_frame_ms: Cell<Option<u64>>,
    transcripts: bool,
    reader: TranscriptViewport,
}
impl AgentsPanel {
    pub fn set_transcripts(&mut self, enabled: bool) {
        self.transcripts = enabled;
        if !enabled {
            self.reader = TranscriptViewport::default();
        }
    }
    pub fn new(key: RowKey) -> Self {
        Self {
            key,
            mode: PanelMode::List,
            previous: PanelMode::List,
            cursor: 0,
            shown_id: None,
            scroll: 0,
            follow: true,
            draft: String::new(),
            flash: None,
            command: None,
            pending: None,
            close: false,
            keys: KeyMap::defaults(),
            style: SubagentStyle::default(),
            spawning: Cell::new(Spawning::Unknown),
            running: Cell::new(None),
            viewport: Cell::new(20),
            rendered_scroll: Cell::new(0),
            now_ms: 0,
            armed_at: None,
            motion: crate::theme::Motion::Reduced,
            next_frame_ms: Cell::new(None),
            transcripts: false,
            reader: TranscriptViewport::default(),
        }
    }
    pub fn key(&self) -> &RowKey {
        &self.key
    }
    pub fn set_key(&mut self, key: RowKey) {
        let keys = self.keys.clone();
        let style = self.style.clone();
        *self = Self::new(key);
        self.keys = keys;
        self.style = style;
    }
    pub fn mode(&self) -> PanelMode {
        self.mode
    }
    pub fn set_keymap(&mut self, keys: &KeyMap) {
        self.keys = keys.clone();
    }
    pub fn set_style(&mut self, style: SubagentStyle) {
        self.style = style;
    }
    pub fn set_motion(&mut self, motion: crate::theme::Motion) {
        self.motion = motion;
    }
    pub fn wake_after_ms(&self) -> Option<u64> {
        self.next_frame_ms.get()
    }
    pub fn set_spawning(&mut self, spawning: Spawning, running: Option<u32>) {
        self.spawning.set(spawning);
        self.running.set(running);
    }
    /// Show the gateway-wide pause question after a slash command.
    pub fn confirm_pause(&mut self) {
        if self.mode != PanelMode::ConfirmPause {
            self.previous = self.mode;
            self.mode = PanelMode::ConfirmPause;
        }
    }
    pub fn take_pending_action(&mut self) -> Option<SubagentAction> {
        self.pending.take()
    }
    pub fn take_close_request(&mut self) -> bool {
        std::mem::take(&mut self.close)
    }
    pub fn tick(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
        if self
            .armed_at
            .is_some_and(|t| now_ms.saturating_sub(t) > 3000)
        {
            self.armed_at = None;
        }
    }
    pub fn selected_id(&self, tree: &SubagentTree) -> Option<String> {
        self.selected(tree).map(|r| r.id.clone())
    }
    /// The child session selected in a viewing mode. A queued child may have no session yet.
    pub fn pane_target(&self, tree: &SubagentTree) -> Option<(RowKey, String)> {
        if !matches!(
            self.mode,
            PanelMode::List | PanelMode::Detail | PanelMode::Tail
        ) {
            return None;
        }
        let row = self.selected(tree)?;
        let session_id = row.child_session_id.as_ref().filter(|id| !id.is_empty())?;
        Some((
            RowKey {
                profile: self.key.profile.clone(),
                session_id: session_id.clone(),
            },
            row.goal.clone(),
        ))
    }
    fn selected<'a>(&self, tree: &'a SubagentTree) -> Option<&'a SubagentRow> {
        if self.mode != PanelMode::List
            && let Some(id) = &self.shown_id
        {
            return tree.get(id);
        }
        let rows = tree.rows_in_order();
        if self.transcripts && self.cursor >= rows.len() && tree.finished_children().len() > 0 {
            return None;
        }
        rows.get(self.cursor.min(rows.len().saturating_sub(1)))
            .map(|r| tree.row(r.index))
    }
    fn list_len(&self, tree: &SubagentTree, active: usize) -> usize {
        if self.transcripts {
            active + tree.finished_children().len()
        } else {
            active
        }
    }
    pub fn backspace(&mut self) {
        self.flash = None;
        if self.mode == PanelMode::Steer {
            self.draft.pop();
        }
    }
    pub fn type_char(&mut self, c: char) {
        self.flash = None;
        match self.mode {
            PanelMode::Steer if !c.is_control() && self.draft.chars().count() < 4000 => {
                self.draft.push(c)
            }
            PanelMode::ConfirmPause => match c.to_ascii_lowercase() {
                'y' => {
                    self.pending = Some(SubagentAction::ConfirmPause(true));
                    self.mode = self.previous;
                }
                'n' => self.mode = self.previous,
                _ => {}
            },
            _ => {}
        }
    }
    pub fn set_flash(&mut self, text: String) {
        self.flash = Some(literal(&text));
    }
    /// A flash that is shown whole, however many rows it takes.
    pub fn set_command_flash(&mut self, notice: &CommandNotice) {
        self.set_flash(notice.line());
        self.command = Some(notice.clone());
    }
    fn flash_rows(&self, width: u16, most: usize) -> Vec<String> {
        let Some(flash) = &self.flash else {
            return Vec::new();
        };
        let mut rows = match &self.command {
            Some(notice) if *flash == literal(&notice.line()) => {
                notice.rows(usize::from(width), most)
            }
            _ => vec![flash.clone()],
        };
        rows.truncate(most);
        rows.iter().map(|row| literal(row)).collect()
    }
    pub fn clear_flash(&mut self) {
        self.flash = None;
    }
    pub fn handle(&mut self, action: Action, tree: &SubagentTree) -> Option<SubagentAction> {
        self.flash = None;
        if self.mode == PanelMode::ConfirmPause {
            if action == Action::AgentsBack {
                self.mode = self.previous;
            }
            return None;
        }
        if self.mode == PanelMode::Steer {
            if action == Action::AgentsBack {
                self.mode = self.previous;
                self.draft.clear();
            } else if action == Action::AgentsTail {
                self.mode = self.previous;
                let text = self.draft.trim().to_owned();
                self.draft.clear();
                if !text.is_empty() {
                    return self
                        .shown_id
                        .clone()
                        .map(|id| SubagentAction::Steer { id, text });
                }
                self.flash = Some("Type an instruction first.".to_owned());
            }
            return None;
        }
        let active = tree.rows_in_order().len();
        let total = self.list_len(tree, active);
        if self.mode == PanelMode::List {
            self.cursor = self.cursor.min(total.saturating_sub(1));
        }
        let step = self.viewport.get().max(1);
        match action {
            Action::AgentsTranscript if self.transcripts => {
                let id = if self.mode == PanelMode::List && self.cursor >= active {
                    tree.finished_children()
                        .nth(self.cursor - active)
                        .map(|r| r.id.clone())
                } else {
                    self.selected_id(tree)
                };
                self.reader = TranscriptViewport::default();
                self.armed_at = None;
                return id.map(SubagentAction::OpenTranscript);
            }
            Action::AgentsClose | Action::AgentsPanel => self.close = true,
            Action::AgentsBack => {
                if self.mode == PanelMode::List {
                    self.close = true;
                } else {
                    let tail = self.mode == PanelMode::Tail;
                    self.mode = PanelMode::List;
                    self.scroll = 0;
                    if tail {
                        self.pending = Some(SubagentAction::CloseTail);
                    }
                }
            }
            Action::AgentsTail | Action::AgentsDetail => {
                if let Some(id) = self.selected_id(tree) {
                    self.shown_id = Some(id);
                    self.mode = if action == Action::AgentsTail {
                        PanelMode::Tail
                    } else {
                        PanelMode::Detail
                    };
                    self.follow = true;
                    self.scroll = 0;
                }
            }
            Action::AgentsUp
            | Action::AgentsDown
            | Action::AgentsPageUp
            | Action::AgentsPageDown
            | Action::AgentsTop
            | Action::AgentsBottom => {
                if self.mode != PanelMode::List && self.follow {
                    self.scroll = self.rendered_scroll.get();
                }
                let delta = if matches!(action, Action::AgentsPageUp | Action::AgentsPageDown) {
                    step
                } else {
                    1
                };
                let position = if self.mode == PanelMode::List {
                    &mut self.cursor
                } else {
                    &mut self.scroll
                };
                match action {
                    Action::AgentsTop => *position = 0,
                    Action::AgentsBottom => {
                        *position = if self.mode == PanelMode::List {
                            total.saturating_sub(1)
                        } else {
                            usize::MAX
                        }
                    }
                    Action::AgentsUp | Action::AgentsPageUp => {
                        *position = position.saturating_sub(delta)
                    }
                    _ => *position = position.saturating_add(delta),
                }
                if self.mode == PanelMode::List {
                    self.cursor = self.cursor.min(total.saturating_sub(1));
                } else {
                    self.follow = action == Action::AgentsBottom;
                }
            }
            Action::AgentsStop => return self.selected_id(tree).map(SubagentAction::Stop),
            Action::AgentsStopAll => {
                let armed = self
                    .armed_at
                    .take()
                    .is_some_and(|t| self.now_ms.saturating_sub(t) <= 3000);
                if armed {
                    return Some(SubagentAction::ConfirmStopAll);
                }
                self.armed_at = Some(self.now_ms);
                return Some(SubagentAction::StopAll);
            }
            Action::AgentsPause => {
                if matches!(self.spawning.get(), Spawning::Paused(_)) {
                    return Some(SubagentAction::Resume);
                }
                self.previous = self.mode;
                self.mode = PanelMode::ConfirmPause;
                return Some(SubagentAction::RequestPause);
            }
            Action::AgentsSteer => {
                if let Some(row) = self.selected(tree) {
                    let refusal = if row.state == RowState::Queued {
                        Some(ControlOutcome::NotStarted {
                            goal: row.goal.clone(),
                        })
                    } else if row.state.is_terminal() {
                        Some(ControlOutcome::AlreadyFinished {
                            goal: row.goal.clone(),
                        })
                    } else if row.accepting_steer == Some(false) {
                        Some(ControlOutcome::SteerRejected {
                            goal: row.goal.clone(),
                        })
                    } else {
                        None
                    };
                    if let Some(outcome) = refusal {
                        self.flash = Some(outcome_text(&outcome));
                    } else {
                        self.shown_id = Some(row.id.clone());
                        self.previous = self.mode;
                        self.mode = PanelMode::Steer;
                        self.draft.clear();
                    }
                }
            }
            _ => {}
        }
        None
    }
    fn hint(&self, action: Action, description: &str) -> Option<String> {
        self.keys.label(action).map(|key| {
            format!(
                "{} {description}",
                if key == "Shift+X" {
                    "X".into()
                } else if key.len() == 1 {
                    key.to_lowercase()
                } else {
                    key
                }
            )
        })
    }
    /// Key hints in three groups: look at a child, control it, move around.
    fn footer_groups(&self) -> Vec<String> {
        let stop_all = if self.armed_at.is_some() {
            "again to stop all"
        } else {
            "stop all"
        };
        let pause = if matches!(self.spawning.get(), Spawning::Paused(_)) {
            "resume spawns"
        } else {
            "pause spawns"
        };
        let back = if self.mode == PanelMode::List {
            "close"
        } else {
            "back"
        };
        let groups: [&[(Action, &str)]; 3] = [
            &[
                (Action::AgentsTail, "tail"),
                (Action::AgentsTranscript, "transcript"),
                (Action::AgentsDetail, "detail"),
                (Action::AgentsOpenInPane, "new pane"),
            ],
            &[
                (Action::AgentsSteer, "steer"),
                (Action::AgentsStop, "stop"),
                (Action::AgentsStopAll, stop_all),
                (Action::AgentsPause, pause),
            ],
            &[
                (Action::AgentsNextSession, "session"),
                (Action::AgentsBack, back),
            ],
        ];
        groups
            .into_iter()
            .map(|group| {
                group
                    .iter()
                    .filter(|(action, _)| self.transcripts || *action != Action::AgentsTranscript)
                    .filter_map(|(a, s)| self.hint(*a, s))
                    .collect::<Vec<_>>()
                    .join(" · ")
            })
            .filter(|group| !group.is_empty())
            .collect()
    }
    fn footer(&self) -> String {
        self.footer_groups().join("   ")
    }
    /// The groups run together with the same separator when the gaps do not fit.
    fn footer_for(&self, width: u16) -> String {
        let spaced = self.footer();
        if spaced.width() <= usize::from(width) {
            spaced
        } else {
            let hints = self.footer_groups().join(" · ");
            if self.keys.label(Action::AgentsBack).is_some() {
                crate::footer::with_recovery(&hints, width)
            } else {
                hints
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &self,
        tree: &SubagentTree,
        header: &PanelHeader,
        tail: Option<&TailView>,
        width: u16,
        height: u16,
        now: Clock,
    ) -> Vec<Line<'static>> {
        self.render_lines(
            tree,
            header,
            tail,
            Rect::new(0, 0, width, height),
            now,
            &ViewStyles::default(),
        )
        .0
    }

    /// Draw the full-screen panel with its resolved text and selection styles.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_with_theme(
        &self,
        tree: &SubagentTree,
        header: &PanelHeader,
        tail: Option<&TailView>,
        area: Rect,
        buf: &mut Buffer,
        now: Clock,
        views: &ViewStyles,
    ) {
        let (lines, selected) = self.render_lines(tree, header, tail, area, now, views);
        for (offset, line) in (0..area.height).zip(lines) {
            let y = area.y + offset;
            buf.set_line(area.x, y, &line, area.width);
            if selected == Some(usize::from(offset)) {
                chrome::selected_row(
                    buf,
                    Rect::new(area.x, y, area.width, 1),
                    views,
                    t::LIST_SELECTED,
                );
            }
        }
        views.finish(area, buf, t::LIST_BACKGROUND, true);
    }

    fn render_lines(
        &self,
        tree: &SubagentTree,
        header: &PanelHeader,
        tail: Option<&TailView>,
        area: Rect,
        now: Clock,
        views: &ViewStyles,
    ) -> (Vec<Line<'static>>, Option<usize>) {
        let Rect { width, height, .. } = area;
        self.next_frame_ms.set(None);
        if width == 0 || height == 0 {
            return (vec![], None);
        }
        self.spawning.set(header.spawning);
        let counts = tree.counts();
        if !matches!(header.spawning, Spawning::Unknown) && self.running.get().is_none() {
            self.running
                .set(Some(counts.live.saturating_sub(counts.queued)));
        }
        let resolved = views.active().then(|| views.subagent_style());
        let style = resolved.as_ref().unwrap_or(&self.style);
        let mode = if matches!(self.mode, PanelMode::Steer | PanelMode::ConfirmPause) {
            self.previous
        } else {
            self.mode
        };
        let rows = tree.rows_in_order();
        let total = self.list_len(tree, rows.len());
        let mut lines = vec![chrome::header(
            views,
            &panel_header(tree, header, width),
            t::AGENTS_HEADER,
            style.header,
        )];
        // A short terminal keeps its rows and gives up the extra header lines.
        let tall = height >= 12;
        if tall {
            lines.push(Line::styled(
                cut_to_width(
                    &status_line(header.spawning, shared_model(tree, &rows)),
                    width,
                ),
                style.hint,
            ));
        }
        let clock = AgentClock {
            now_ms: now.mono_ms,
            motion: self.motion,
        };
        let list = (mode == PanelMode::List && !rows.is_empty())
            .then(|| ListLayout::new(tree, &rows, width, now, clock, !views.active()));
        if let Some(list) = &list {
            if tall && let Some(shared) = &list.caption {
                lines.push(Line::styled(
                    cut_to_width(&format!("Task: {shared}"), width),
                    style.hint,
                ));
            }
            if height >= 8 {
                lines.push(Line::styled(list.column_header(), style.hint));
            }
        }
        // The footer and one row of the list stay.
        let room = usize::from(height).saturating_sub(lines.len() + 2);
        let flash_rows = match self.mode {
            PanelMode::Steer | PanelMode::ConfirmPause => Vec::new(),
            _ => self.flash_rows(width, room.max(1)),
        };
        let mut budget =
            usize::from(height).saturating_sub(lines.len() + 1 + flash_rows.len().max(1));
        self.viewport.set(budget);
        let mut selected = None;
        let mut body = match mode {
            PanelMode::Detail => self
                .selected(tree)
                .map(|r| detail(r, &self.key.session_id, width, now))
                .unwrap_or_default(),
            PanelMode::Tail => self
                .selected(tree)
                .map(|r| tail_lines(r, tail, width))
                .unwrap_or_default(),
            _ => {
                if total == 0 {
                    vec![Line::styled(
                        "No subagents in this session yet. They appear when the agent uses delegate_task.",
                        views.inline(t::LIST_EMPTY, Style::new()),
                    )]
                } else {
                    let current = self.cursor.min(total - 1);
                    let start = current.saturating_sub(budget.saturating_sub(1));
                    if budget > 0 {
                        selected = Some(lines.len() + current - start);
                    }
                    self.next_frame_ms.set(
                        rows.iter()
                            .skip(start)
                            .take(budget)
                            .filter_map(|entry| clock.signal(tree.row(entry.index)).wake_ms)
                            .min(),
                    );
                    let mut visible = Vec::new();
                    if let Some(list) = &list {
                        visible.extend(rows.iter().enumerate().skip(start).take(budget).map(
                            |(i, entry)| {
                                list.row(
                                    i,
                                    entry,
                                    tree.row(entry.index),
                                    i == current,
                                    width,
                                    style,
                                )
                            },
                        ));
                    }
                    if self.transcripts {
                        for (i, child) in tree
                            .finished_children()
                            .enumerate()
                            .skip(start.saturating_sub(rows.len()))
                            .take(budget - visible.len())
                        {
                            let marker = if rows.len() + i == current {
                                "▸"
                            } else {
                                " "
                            };
                            let label = if child.goal.is_empty() {
                                &child.id
                            } else {
                                &child.goal
                            };
                            visible.push(Line::styled(
                                format!(
                                    "{marker} {} Finished · {}",
                                    child.state.glyph(),
                                    literal(label)
                                ),
                                views.style(t::LIST_ROW, style.task),
                            ));
                        }
                    }
                    visible
                }
            }
        };
        if mode == PanelMode::Tail && !body.is_empty() && budget > 0 {
            lines.push(body.remove(0));
            budget -= 1;
            self.viewport.set(budget);
        }
        let start = if mode == PanelMode::List {
            0
        } else if self.follow && mode == PanelMode::Tail {
            body.len().saturating_sub(budget)
        } else {
            self.scroll.min(body.len().saturating_sub(budget))
        };
        self.rendered_scroll.set(start);
        lines.extend(body.into_iter().skip(start).take(budget));
        let flash = if self.mode == PanelMode::Steer {
            let goal = self
                .selected(tree)
                .map(|r| literal(&r.goal))
                .unwrap_or_default();
            let prefix = cut_to_width(
                &format!("Steer \"{goal}\": {}", literal(&self.draft)),
                width.saturating_sub(1),
            );
            vec![Line::from(vec![
                Span::styled(prefix, views.inline(t::AGENTS_INPUT, Style::new())),
                Span::styled(" ", Style::new().reversed()),
            ])]
        } else if self.mode == PanelMode::ConfirmPause {
            let count = self
                .running
                .get()
                .filter(|_| !matches!(header.spawning, Spawning::Unknown))
                .map(|n| format!(" {n} running now will continue."))
                .unwrap_or_default();
            vec![Line::styled(
                format!("Pause new subagents for every session on this Hermes gateway?{count} y/n"),
                views.inline(t::DIALOG_WARNING, Style::new()),
            )]
        } else {
            let style = views.inline(t::AGENTS_HELP, Style::new());
            flash_rows
                .into_iter()
                .map(|row| Line::styled(row, style))
                .collect()
        };
        lines.extend(flash);
        lines.truncate(usize::from(height.saturating_sub(1)));
        lines.push(chrome::hints(
            views,
            &self.footer_for(width),
            t::AGENTS_HELP,
            style.hint,
        ));
        let body_style = views.inline(t::LIST_ROW, Style::new());
        let lines = lines
            .into_iter()
            .take(usize::from(height))
            .map(|line| {
                let line_style = body_style.patch(line.style);
                if line.width() <= usize::from(width) {
                    line.style(line_style)
                } else {
                    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
                    Line::styled(cut_to_width(&text, width), line_style)
                }
            })
            .collect();
        (lines, selected)
    }
}

/// Rows are numbered from the newest end. Older pages keep the selection and
/// expansion stable. A replacement page invalidates both.
#[derive(Default)]
struct TranscriptViewport {
    revision: Option<u64>,
    selected: usize,
    expanded: bool,
    awaiting_older: bool,
    pages: Vec<BodyPosition>,
    next: Option<BodyPosition>,
}

/// Byte positions let PageDown resume a large tool result without rewrapping
/// everything above the viewport. The inner offset is in the sanitized line.
#[derive(Clone, Copy, Default)]
struct BodyPosition {
    part: usize,
    line: usize,
    wrapped: usize,
}

impl TranscriptViewport {
    fn sync(&mut self, transcript: &Transcript) {
        if self.revision != transcript.revision() {
            *self = Self {
                revision: transcript.revision(),
                selected: transcript.rows().len().saturating_sub(1),
                ..Self::default()
            };
        } else if self.awaiting_older
            && !transcript.loading()
            && self.selected + 1 < transcript.rows().len()
        {
            self.select(self.selected + 1);
        }
    }

    fn select(&mut self, index: usize) {
        self.selected = index;
        self.expanded = false;
        self.awaiting_older = false;
        self.pages.clear();
        self.next = None;
    }
}

impl AgentsPanel {
    pub fn handle_transcript(
        &mut self,
        action: Action,
        transcript: &Transcript,
        area: Rect,
    ) -> Option<SubagentAction> {
        let reader = &mut self.reader;
        reader.sync(transcript);
        let oldest = transcript.rows().len().saturating_sub(1);
        let step = usize::from(area.height.saturating_sub(2)).max(1);
        match action {
            Action::AgentsBack | Action::AgentsClose | Action::AgentsPanel => {
                self.reader = TranscriptViewport::default();
                return Some(SubagentAction::CloseTranscript);
            }
            Action::AgentsTail
                if transcript
                    .rows()
                    .get(reader.selected)
                    .is_some_and(|r| r.role == "tool") =>
            {
                reader.expanded = !reader.expanded;
                reader.pages.clear();
                reader.next = None;
            }
            Action::AgentsPageDown if reader.next.is_some() => {
                reader.pages.extend(reader.next.take());
            }
            Action::AgentsPageUp if !reader.pages.is_empty() => {
                reader.pages.pop();
                reader.next = None;
            }
            Action::AgentsUp | Action::AgentsPageUp if reader.selected == oldest => {
                if transcript.has_older() && !transcript.loading() {
                    reader.awaiting_older = true;
                    return Some(SubagentAction::OlderTranscript);
                }
            }
            Action::AgentsUp => reader.select(reader.selected + 1),
            Action::AgentsDown if reader.selected > 0 => reader.select(reader.selected - 1),
            Action::AgentsPageUp => reader.select((reader.selected + step).min(oldest)),
            Action::AgentsPageDown if reader.selected > 0 => {
                reader.select(reader.selected.saturating_sub(step));
            }
            Action::AgentsTop => reader.select(oldest),
            Action::AgentsBottom => reader.select(0),
            _ => {}
        }
        None
    }

    pub fn draw_transcript(
        &mut self,
        transcript: &Transcript,
        area: Rect,
        buf: &mut Buffer,
        views: &ViewStyles,
    ) {
        self.next_frame_ms.set(None);
        if area.is_empty() {
            return;
        }
        let reader = &mut self.reader;
        reader.sync(transcript);
        reader.next = None;
        let status = if transcript.loading() {
            " · Loading…"
        } else if transcript.has_older() && reader.selected + 1 >= transcript.rows().len() {
            " · ↑ load older"
        } else {
            ""
        };
        let title = format!("Transcript{status} · {}", literal(transcript.child()));
        let header = chrome::header(views, &title, t::AGENTS_HEADER, self.style.header);
        buf.set_line(area.x, area.y, &header, area.width);
        let end = area.bottom() - 1;
        let mut y = area.y + 1;
        let body = views.style(t::LIST_ROW, self.style.task);
        if y < end && transcript.rows().is_empty() && !transcript.loading() {
            let message = transcript.notice().unwrap_or("No stored messages yet.");
            buf.set_stringn(
                area.x,
                y,
                message,
                usize::from(area.width),
                views.style(t::LIST_EMPTY, self.style.hint),
            );
        }
        for (n, row) in transcript
            .rows()
            .iter()
            .take(reader.selected + 1)
            .rev()
            .enumerate()
        {
            if y >= end {
                break;
            }
            let selected = n == 0;
            let expanded = selected && reader.expanded;
            let label = transcript_label(row, expanded);
            let style = if row.row_kind == RowKind::Compaction {
                views.style(t::LIST_DIVIDER, self.style.hint)
            } else {
                views.style(t::AGENTS_HEADER, self.style.header)
            };
            let marker = if selected { "▸" } else { " " };
            buf.set_stringn(
                area.x,
                y,
                format!("{marker} {label}"),
                usize::from(area.width),
                style,
            );
            if selected {
                chrome::selected_row(
                    buf,
                    Rect::new(area.x, y, area.width, 1),
                    views,
                    t::LIST_SELECTED,
                );
            }
            y += 1;
            if row.role == "tool" && !expanded {
                continue;
            }
            let start = if selected {
                reader.pages.last().copied()
            } else {
                None
            };
            let (drawn, next) = draw_transcript_body(
                row,
                start.unwrap_or_default(),
                Rect::new(area.x, y, area.width, end - y),
                buf,
                body,
            );
            y += drawn;
            if selected {
                reader.next = next;
            }
        }
        if end > area.y {
            let mut hints = vec!["Esc back".to_owned()];
            hints.extend(self.hint(Action::AgentsTail, "toggle tool"));
            hints.extend(self.hint(Action::AgentsUp, "older"));
            hints.extend(self.hint(Action::AgentsDown, "newer"));
            hints.extend(self.hint(Action::AgentsPageUp, "up"));
            hints.extend(self.hint(Action::AgentsPageDown, "down"));
            let footer = chrome::hints(views, &hints.join(" · "), t::AGENTS_HELP, self.style.hint);
            buf.set_line(area.x, end, &footer, area.width);
        }
        views.finish(area, buf, t::LIST_BACKGROUND, true);
    }
}

fn transcript_label(row: &StoredTranscriptRow, expanded: bool) -> String {
    let mut label = if row.row_kind == RowKind::Compaction {
        let count = row
            .compacted_messages
            .map(|n| format!(" · {n} messages"))
            .unwrap_or_default();
        format!("─ Compaction{count} ─")
    } else if row.role == "tool" {
        let marker = if expanded { "−" } else { "+" };
        format!(
            "[{marker}] {}",
            literal(row.name.as_deref().unwrap_or("tool"))
        )
    } else {
        literal(&row.role)
    };
    if row.truncated == Some(true) {
        label.push_str(" · truncated");
    }
    label
}

fn draw_transcript_body(
    row: &StoredTranscriptRow,
    start: BodyPosition,
    area: Rect,
    buf: &mut Buffer,
    style: Style,
) -> (u16, Option<BodyPosition>) {
    if area.is_empty() {
        return (0, None);
    }
    let args = row
        .args
        .as_ref()
        .and_then(|args| serde_json::to_string(args).ok())
        .map(Cow::Owned);
    let content = row.content.as_ref().map(|value| match value {
        serde_json::Value::String(text) => Cow::Borrowed(text.as_str()),
        _ => Cow::Owned(value.to_string()),
    });
    let parts = [
        args.or_else(|| row.context.as_deref().map(Cow::Borrowed)),
        row.reasoning.as_deref().map(Cow::Borrowed),
        row.text.as_deref().map(Cow::Borrowed),
        content,
    ];
    let mut drawn = 0;
    for (part, text) in parts.iter().enumerate().skip(start.part) {
        let Some(text) = text else { continue };
        let mut line = if part == start.part { start.line } else { 0 };
        for raw in text[line..].split_terminator('\n') {
            if drawn == area.height {
                return (
                    drawn,
                    Some(BodyPosition {
                        part,
                        line,
                        wrapped: 0,
                    }),
                );
            }
            let text = sanitize(raw);
            let offset = if (part, line) == (start.part, start.line) {
                start.wrapped
            } else {
                0
            };
            let mut rows = WrapRows::new(&text[offset..], usize::from(area.width));
            while let Some(piece) = rows.next() {
                buf.set_string(area.x, area.y + drawn, piece.as_ref(), style);
                drawn += 1;
                if drawn == area.height && rows.has_more() {
                    return (
                        drawn,
                        Some(BodyPosition {
                            part,
                            line,
                            wrapped: text.len() - rows.rest_len(),
                        }),
                    );
                }
            }
            line += raw.len() + 1;
        }
    }
    (drawn, None)
}

fn panel_header(tree: &SubagentTree, header: &PanelHeader, width: u16) -> String {
    let counts = tree.counts();
    let title = if header.title.trim().is_empty() {
        "Untitled session"
    } else {
        &header.title
    };
    let left = format!("Subagents · {}", literal(title));
    let mut right = format!("{} running", counts.live.saturating_sub(counts.queued));
    for (count, word) in [
        (counts.queued, "queued"),
        (counts.terminal, "finished"),
        (counts.failed, "failed"),
    ] {
        if count > 0 {
            right.push_str(&format!(" · {count} {word}"));
        }
    }
    let w = usize::from(width);
    if right.width() + 2 >= w {
        return cut_to_width(&right, width);
    }
    let left = cut_to_width(&left, (w - right.width() - 2) as u16);
    format!(
        "{left}{}{right}",
        " ".repeat(w - left.width() - right.width())
    )
}
/// The model every row uses, when there is one.
fn shared_model(tree: &SubagentTree, rows: &[TreeRow]) -> Option<String> {
    let first = model_name(tree.row(rows.first()?.index));
    rows.iter()
        .all(|entry| model_name(tree.row(entry.index)) == first)
        .then_some(first)
        .filter(|model| !model.is_empty())
}
fn model_name(row: &SubagentRow) -> String {
    route_label(row, u16::MAX)
}
/// The second header line: what spawning allows, plus the model when all rows use one.
fn status_line(spawning: Spawning, model: Option<String>) -> String {
    let (state, caps) = match spawning {
        Spawning::Unknown => ("Spawning state unknown", None),
        Spawning::On(c) => ("Spawning on", c),
        Spawning::Paused(c) => ("Spawning paused for all sessions", c),
    };
    let mut text = state.to_owned();
    if let Some(c) = caps {
        text.push_str(&format!(
            " · up to {} at once · max nesting {}",
            c.max_concurrent_children, c.max_spawn_depth
        ));
    }
    if let Some(model) = model {
        text.push_str(&format!(" · model {model}"));
    }
    text
}
fn elapsed(row: &SubagentRow, now: Clock) -> String {
    if row.state.is_terminal() {
        row.duration_s.map(format_elapsed).unwrap_or_default()
    } else {
        format_elapsed(
            row.started_at
                .map(|t| now.wall_s - t)
                .unwrap_or_else(|| now.mono_ms.saturating_sub(row.first_seen_ms) as f64 / 1000.0),
        )
    }
}
fn pad(text: &str, width: u16) -> String {
    let text = cut_to_width(text, width);
    format!(
        "{text}{}",
        " ".repeat(usize::from(width).saturating_sub(text.width()))
    )
}
/// Narrow terminals drop the model, tool count and activity columns.
const WIDE_LIST: u16 = 100;
/// Least columns the activity cell keeps when the task column grows.
const MIN_ACTIVITY: usize = 20;

fn right_align(text: &str, width: usize) -> String {
    format!("{}{text}", " ".repeat(width.saturating_sub(text.width())))
}

/// Column sizes and cell text for the list, worked out from the rows in view.
struct ListLayout {
    labels: Vec<String>,
    caption: Option<String>,
    /// Columns from after the marker to the end of the task label.
    task_w: usize,
    /// The model column, absent when every row uses one model or the terminal is narrow.
    models: Option<(Vec<String>, usize)>,
    times: Vec<String>,
    time_w: usize,
    clock: AgentClock,
    legacy_selection: bool,
    /// The tool count column, absent on a narrow terminal.
    tools: Option<(Vec<String>, usize)>,
}
impl ListLayout {
    fn new(
        tree: &SubagentTree,
        rows: &[TreeRow],
        width: u16,
        now: Clock,
        clock: AgentClock,
        legacy_selection: bool,
    ) -> Self {
        let width = usize::from(width);
        let wide = width >= usize::from(WIDE_LIST);
        let goals: Vec<_> = rows
            .iter()
            .map(|e| tree.row(e.index).goal.as_str())
            .collect();
        let found = task_labels(&goals);
        let times: Vec<String> = rows
            .iter()
            .map(|e| {
                let row = tree.row(e.index);
                let signal = clock.signal(row);
                if signal.glyph == '◌' {
                    signal.label.into_owned()
                } else {
                    format!("{} {}", signal.label, elapsed(row, now))
                        .trim_end()
                        .to_owned()
                }
            })
            .collect();
        let time_w = times
            .iter()
            .map(|t| t.width())
            .max()
            .unwrap_or(0)
            .max("Time".width());
        let names: Vec<String> = rows.iter().map(|e| model_name(tree.row(e.index))).collect();
        let models = (width >= 60 && names.iter().any(|name| name != &names[0])).then(|| {
            let w = names
                .iter()
                .map(|n| n.width())
                .max()
                .unwrap_or(0)
                .max("Model".width());
            let cols = w.min(width / 3);
            (
                rows.iter()
                    .map(|e| route_label(tree.row(e.index), cols as u16))
                    .collect(),
                cols,
            )
        });
        let tools = wide.then(|| {
            let counts: Vec<String> = rows
                .iter()
                .map(|e| {
                    tree.row(e.index)
                        .tool_count
                        .map(|n| n.to_string())
                        .unwrap_or_default()
                })
                .collect();
            let w = counts
                .iter()
                .map(|c| c.width())
                .max()
                .unwrap_or(0)
                .max("Tools".width());
            (counts, w)
        });
        let mut fixed = 2 + 2 + time_w;
        if let Some((_, w)) = &models {
            fixed += 2 + w;
        }
        if let Some((_, w)) = &tools {
            fixed += 2 + w;
        }
        if wide {
            fixed += 2 + MIN_ACTIVITY;
        }
        let room = width.saturating_sub(fixed);
        let limit = if wide {
            room.min((width * 2 / 5).max(14))
        } else {
            room
        };
        let natural = rows
            .iter()
            .zip(&found.labels)
            .map(|(e, label)| 2 * usize::from(e.depth.min(8)) + 2 + label.width())
            .max()
            .unwrap_or(0);
        Self {
            labels: found.labels,
            caption: found.shared,
            task_w: natural.min(limit.max(14)),
            models,
            times,
            time_w,
            clock,
            legacy_selection,
            tools,
        }
    }
    /// Dim column titles lined up over the cells.
    fn column_header(&self) -> String {
        let mut text = format!("  {}", pad("  Task", self.task_w as u16));
        if let Some((_, w)) = &self.models {
            text.push_str(&format!("  {}", pad("Model", *w as u16)));
        }
        text.push_str(&format!("  {}", right_align("State", self.time_w)));
        if let Some((_, w)) = &self.tools {
            text.push_str(&format!("  {}", right_align("Tools", *w)));
            text.push_str("  Activity");
        }
        text.trim_end().to_owned()
    }
    fn row(
        &self,
        at: usize,
        entry: &TreeRow,
        row: &SubagentRow,
        selected: bool,
        width: u16,
        style: &SubagentStyle,
    ) -> Line<'static> {
        let indent = 2 * usize::from(entry.depth.min(8));
        let reverse = selected && self.legacy_selection;
        let base = if reverse {
            Style::new().reversed().bold()
        } else {
            Style::new()
        };
        let dim = if reverse {
            style.hint.reversed()
        } else {
            style.hint
        };
        let label = pad(
            &self.labels[at],
            self.task_w
                .saturating_sub(indent + 2)
                .min(usize::from(u16::MAX)) as u16,
        );
        // In the legacy palette, the reverse video starts after the status glyph.
        let mut cells = vec![(label, style.task.patch(base))];
        if let Some((names, w)) = &self.models {
            cells.push((
                format!("  {}", pad(&names[at], *w as u16)),
                style.model.patch(base),
            ));
        }
        cells.push((
            format!("  {}", right_align(&self.times[at], self.time_w)),
            base,
        ));
        if let Some((counts, w)) = &self.tools {
            cells.push((format!("  {}", right_align(&counts[at], *w)), base));
        }
        let used: usize =
            2 + indent + 2 + cells.iter().map(|(text, _)| text.width()).sum::<usize>();
        let mut spans = vec![
            Span::raw(format!(
                "{}{}",
                if selected { "▸ " } else { "  " },
                " ".repeat(indent)
            )),
            Span::styled(
                self.clock.signal(row).glyph.to_string(),
                style.state(row.state),
            ),
            Span::styled(" ", base),
        ];
        if self.tools.is_some() {
            let room = usize::from(width).saturating_sub(used + 2);
            let text = cut_to_width(&activity(row), room.min(usize::from(u16::MAX)) as u16);
            cells.push((format!("  {text}"), dim));
        }
        spans.extend(
            cells
                .into_iter()
                .map(|(text, style)| Span::styled(text, style)),
        );
        if selected {
            let gap = usize::from(width).saturating_sub(spans.iter().map(Span::width).sum());
            if gap > 0 {
                let style = if reverse {
                    Style::new().reversed()
                } else {
                    Style::new()
                };
                spans.push(Span::styled(" ".repeat(gap), style));
            }
        } else {
            while let Some(last) = spans.last_mut() {
                let kept = last.content.trim_end().len();
                if kept == 0 {
                    spans.pop();
                } else {
                    last.content = last.content[..kept].to_owned().into();
                    break;
                }
            }
        }
        Line::from(spans)
    }
}
fn status(row: &SubagentRow) -> Cow<'static, str> {
    if let Some(word) = row.said {
        return word.to_string().into();
    }
    match row.state {
        RowState::Queued => "queued",
        RowState::Running => "running",
        RowState::Completed => "completed",
        RowState::Failed(FailKind::Failed) => "failed",
        RowState::Failed(FailKind::Error) => "error",
        RowState::Failed(FailKind::Timeout) => "timed out",
        RowState::Interrupted => "stopped",
        RowState::Gone => "ended; result not seen",
    }
    .into()
}
fn wrap(text: &str, width: u16) -> Vec<Line<'static>> {
    if width == 0 {
        return vec![];
    }
    let mut result = Vec::new();
    let mut line = String::new();
    for c in sanitize(text).chars() {
        if c == '\n' {
            result.push(Line::from(std::mem::take(&mut line)));
            continue;
        }
        if format!("{line}{c}").width() > usize::from(width) && !line.is_empty() {
            result.push(Line::from(std::mem::take(&mut line)));
        }
        line.push(c);
    }
    if !line.is_empty() {
        result.push(Line::from(line));
    }
    result
}
fn detail(row: &SubagentRow, session_id: &str, width: u16, now: Clock) -> Vec<Line<'static>> {
    let mut fields = vec![
        format!("Goal: {}", literal(&row.goal)),
        format!(
            "Status: {}{}",
            status(row),
            if row.stop_requested {
                " (stopping)"
            } else {
                ""
            }
        ),
        format!("Id: {}", literal(&row.id)),
        format!("Session ID: {}", literal(session_id)),
    ];
    if let Some(parent) = &row.parent_id {
        fields.push(format!("Parent: {}", literal(parent)));
    }
    if let Some(depth) = row.depth {
        fields.push(format!("Depth: {depth}"));
    }
    if let Some(model) = &row.model {
        fields.push(format!("Model: {}", literal(model)));
    }
    fields.push(format!(
        "Reasoning effort: {}",
        literal(row.effort.as_deref().unwrap_or("unknown"))
    ));
    if row.state == RowState::Running {
        fields.push(format!(
            "Last update: {} ago",
            format_elapsed(now.mono_ms.saturating_sub(row.last_event_ms) as f64 / 1000.0)
        ));
    }
    if !row.toolsets.is_empty() {
        fields.push(format!("Toolsets: {}", literal(&row.toolsets.join(", "))));
    }
    fields.push(format!("Started: {} ago", elapsed(row, now)));
    if let Some(duration) = row.duration_s {
        fields.push(format!("Duration: {}", format_elapsed(duration)));
    }
    if let Some(n) = row.tool_count {
        fields.push(format!(
            "Tools: {n}{}",
            row.last_tool
                .as_ref()
                .map(|t| format!(", last {}", literal(t)))
                .unwrap_or_default()
        ));
    }
    let tokens = [
        ("in", row.input_tokens),
        ("out", row.output_tokens),
        ("reasoning", row.reasoning_tokens),
    ]
    .into_iter()
    .filter_map(|(k, v)| v.map(|v| format!("{k} {v}")))
    .collect::<Vec<_>>();
    if !tokens.is_empty() {
        fields.push(format!("Tokens: {}", tokens.join(" · ")));
    }
    if let Some(n) = row.api_calls {
        fields.push(format!("API calls: {n}"));
    }
    for (label, files) in [
        ("Files read", &row.files_read),
        ("Files written", &row.files_written),
    ] {
        if !files.is_empty() {
            fields.push(format!(
                "{label}: {}",
                files
                    .iter()
                    .take(10)
                    .map(|f| literal(f))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            if files.len() > 10 {
                fields.push(format!("  … +{} more", files.len() - 10));
            }
        }
    }
    if let Some(summary) = &row.summary {
        fields.push(format!("Summary: {}", literal(summary)));
    }
    if !row.activity.is_empty() {
        fields.push("Activity:".into());
        fields.extend(
            row.activity
                .iter()
                .map(clean_activity)
                .filter(|a| !a.is_empty()),
        );
    }
    fields.push(format!(
        "Steering: {}",
        match row.accepting_steer {
            Some(true) => "accepted",
            Some(false) => "closed",
            None => "unknown",
        }
    ));
    fields
        .into_iter()
        .flat_map(|text| word_wrapped(&text, width).into_iter().map(Line::from))
        .collect()
}
fn tail_lines(row: &SubagentRow, tail: Option<&TailView>, width: u16) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(format!(
        "Live transcript · \"{}\"{}",
        literal(&row.goal),
        if tail.is_some_and(|t| t.truncated) {
            " (latest 16 KB; older lines cut)"
        } else {
            ""
        }
    ))];
    if let Some(text) = tail.and_then(|t| t.text.as_ref()).filter(|t| !t.is_empty()) {
        for line in text.lines() {
            lines.extend(wrap(&line.replace('\t', "    "), width));
        }
    } else {
        lines.push(Line::from(if tail.is_some_and(|t| t.ever_failed) {
            "Live transcript unavailable."
        } else {
            "No live transcript yet."
        }));
    }
    lines
}
/// Children a finished card lists before it counts the rest.
const CARD_CHILDREN: usize = 10;
/// Wrapped lines a finished card gives one child's result.
const CARD_RESULT_LINES: usize = 3;
/// Under this width a card puts each child's model and duration on the line below its goal.
const CARD_STACK_WIDTH: u16 = 60;
/// A goal is cut no shorter than this before the model name is shortened instead.
const CARD_MIN_GOAL: usize = 12;

/// The card committed for one finished delegation.
///
/// A header with the counts, the longest duration and the tokens used, then one block per
/// child: its glyph and short goal with the model and duration dimmed at the right, up to three
/// wrapped lines of its result, the files it wrote, and a failed child's reason on its own line.
/// Ten children are listed; more end with `… +N more`.
pub fn batch_block_lines(
    batch: &FinishedBatch,
    width: u16,
    style: &SubagentStyle,
) -> Vec<Line<'static>> {
    if width == 0 {
        return vec![];
    }
    let mut lines: Vec<Line<'static>> = card_header(batch, width)
        .into_iter()
        .map(|text| Line::styled(text, style.header))
        .collect();
    let shown = &batch.rows[..batch.rows.len().min(CARD_CHILDREN)];
    let goals: Vec<String> = shown.iter().map(|(row, _)| literal(&row.goal)).collect();
    let found = task_labels(&goals.iter().map(String::as_str).collect::<Vec<_>>());
    if let Some(shared) = &found.shared {
        lines.push(Line::styled(
            cut_to_width(&format!("  Task: {shared}"), width),
            style.hint,
        ));
    }
    for ((row, depth), label) in shown.iter().zip(&found.labels) {
        lines.extend(card_child(row, *depth, label, width, style));
    }
    if batch.rows.len() > CARD_CHILDREN {
        lines.push(Line::styled(
            cut_to_width(
                &format!("  … +{} more", batch.rows.len() - CARD_CHILDREN),
                width,
            ),
            style.hint,
        ));
    }
    lines
}
/// `⎇ Subagents · 3 finished · 2 done · 1 failed · longest 1m 12s · 8.5k tokens`, leaving out
/// counts of zero. When that is too wide, the duration and tokens move to a second line; when the
/// counts are still too wide, the mark alone stands for `Subagents` and the counts wrap. No label
/// is split.
fn card_header(batch: &FinishedBatch, width: u16) -> Vec<String> {
    let count = |wanted: fn(RowState) -> bool| {
        batch
            .rows
            .iter()
            .filter(|(row, _)| wanted(row.state))
            .count()
    };
    let mut counts = vec![format!("{} finished", batch.rows.len())];
    for (n, word) in [
        (count(|state| state == RowState::Completed), "done"),
        (
            count(|state| matches!(state, RowState::Failed(_) | RowState::Gone)),
            "failed",
        ),
        (count(|state| state == RowState::Interrupted), "stopped"),
    ] {
        if n > 0 {
            counts.push(format!("{n} {word}"));
        }
    }
    let mut facts = Vec::new();
    if let Some(seconds) = batch
        .rows
        .iter()
        .filter_map(|(row, _)| row.duration_s)
        .reduce(f64::max)
    {
        facts.push(format!("longest {}", format_elapsed(seconds)));
    }
    facts.extend(card_tokens(batch));
    let columns = usize::from(width);
    let whole = format!(
        "⎇ Subagents · {}",
        [&counts[..], &facts[..]].concat().join(" · ")
    );
    if whole.width() <= columns {
        return vec![whole];
    }
    let title = format!("⎇ Subagents · {}", counts.join(" · "));
    let mut lines = if title.width() <= columns {
        vec![title]
    } else {
        packed("⎇ ", &counts, width)
    };
    lines.extend(packed("  ", &facts, width));
    lines
}
/// `parts` joined by ` · ` in lines no wider than `width`. The first line starts with `lead` and
/// the rest are indented two columns. A part is never split; one wider than a line is cut.
fn packed(lead: &str, parts: &[String], width: u16) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for part in parts {
        if !line.is_empty() && line.width() + 3 + part.width() <= usize::from(width) {
            line.push_str(" · ");
            line.push_str(part);
            continue;
        }
        if !line.is_empty() {
            lines.push(cut_to_width(&line, width));
        }
        let indent = if lines.is_empty() { lead } else { "  " };
        line = format!("{indent}{part}");
    }
    if !line.is_empty() {
        lines.push(cut_to_width(&line, width));
    }
    lines
}
/// The input and output tokens the children reported, as `8.5k tokens`. A `+` marks a lower
/// bound: some child left a count out, or sent one below zero, which is no count. `None` when no
/// child reported a count, or when the sum would pass the largest count a card can hold.
fn card_tokens(batch: &FinishedBatch) -> Option<String> {
    let mut total: u64 = 0;
    let mut counted = false;
    let mut partial = false;
    for reported in batch
        .rows
        .iter()
        .flat_map(|(row, _)| [row.input_tokens, row.output_tokens])
    {
        match reported.and_then(|n| u64::try_from(n).ok()) {
            Some(n) => {
                total = total.checked_add(n)?;
                counted = true;
            }
            None => partial = true,
        }
    }
    counted.then(|| token_count(total, partial))
}
/// `950 tokens`, `8.5k tokens`, `1.2M+ tokens`: figures are cut, never rounded up, and `at_least`
/// adds the `+` of a lower bound.
fn token_count(tokens: u64, at_least: bool) -> String {
    let tenths = |tenths: u64, unit: &str| {
        if tenths.is_multiple_of(10) {
            format!("{}{unit}", tenths / 10)
        } else {
            format!("{}.{}{unit}", tenths / 10, tenths % 10)
        }
    };
    let count = match tokens {
        0..=999 => tokens.to_string(),
        1_000..=99_999 => tenths(tokens / 100, "k"),
        100_000..=999_999 => format!("{}k", tokens / 1_000),
        1_000_000..=99_999_999 => tenths(tokens / 100_000, "M"),
        _ => format!("{}M", tokens / 1_000_000),
    };
    let plus = if at_least { "+" } else { "" };
    let noun = if tokens == 1 && !at_least {
        "token"
    } else {
        "tokens"
    };
    format!("{count}{plus} {noun}")
}
/// One child's block in a finished card.
fn card_child(
    row: &SubagentRow,
    depth: u8,
    label: &str,
    width: u16,
    style: &SubagentStyle,
) -> Vec<Line<'static>> {
    let indent = 2 + 2 * usize::from(depth);
    let body = " ".repeat(indent + 2);
    let room = usize::from(width).saturating_sub(indent + 2);
    let goal = if label.is_empty() {
        "Untitled task"
    } else {
        label
    };
    let goal_line = |goal: &str| {
        vec![
            Span::raw(" ".repeat(indent)),
            Span::styled(row.state.glyph().to_string(), style.state(row.state)),
            Span::raw(format!(" {goal}")),
        ]
    };
    let mut lines = Vec::new();
    let meta = card_meta(row, usize::MAX);
    if width < CARD_STACK_WIDTH || meta.is_empty() || room < CARD_MIN_GOAL + 4 {
        if room == 0 {
            return vec![Line::styled(
                cut_to_width(
                    &format!("{}{}", " ".repeat(indent), row.state.glyph()),
                    width,
                ),
                style.state(row.state),
            )];
        }
        lines.push(Line::from(goal_line(&cut_to_width(goal, room as u16))));
        if !meta.is_empty() {
            lines.push(Line::from(vec![
                Span::raw(body.clone()),
                Span::styled(cut_to_width(&meta, room as u16), style.hint),
            ]));
        }
    } else {
        // The goal keeps at least a few columns and the model name gives way first.
        let keep = goal.width().min(CARD_MIN_GOAL);
        let meta = card_meta(row, room - 2 - keep);
        let goal = cut_to_width(goal, (room - 2 - meta.width()) as u16);
        let gap = room - goal.width() - meta.width();
        let mut spans = goal_line(&goal);
        spans.push(Span::raw(" ".repeat(gap)));
        spans.push(Span::styled(meta, style.hint));
        lines.push(Line::from(spans));
    }
    if room == 0 {
        return lines;
    }
    for text in card_result(row, room as u16) {
        lines.push(Line::raw(format!("{body}{text}")));
    }
    if !row.files_written.is_empty() {
        lines.push(Line::styled(
            cut_to_width(
                &format!("{body}files written: {}", row.files_written.len()),
                width,
            ),
            style.hint,
        ));
    }
    lines
}
/// `model · effort max · 1m 12s`, each part only when known, no wider than `max`: the model
/// name is shortened first, then the rest is cut.
fn card_meta(row: &SubagentRow, max: usize) -> String {
    let mut rest = Vec::new();
    if let Some(effort) = row.effort.as_deref().filter(|effort| !effort.is_empty()) {
        rest.push(format!("effort {}", literal(effort)));
    }
    if let Some(seconds) = row.duration_s {
        rest.push(format_elapsed(seconds));
    }
    let rest = rest.join(" · ");
    let model = row
        .model
        .as_deref()
        .filter(|model| !model.is_empty())
        .map(literal);
    let max_cols = u16::try_from(max).unwrap_or(u16::MAX);
    match model {
        Some(model) if rest.is_empty() => cut_to_width(&model, max_cols),
        Some(model) => {
            let suffix = format!(" · {rest}");
            let room = max.saturating_sub(suffix.width());
            if room == 0 {
                cut_to_width(&rest, max_cols)
            } else {
                let model = cut_to_width(&model, u16::try_from(room).unwrap_or(u16::MAX));
                format!("{model}{suffix}")
            }
        }
        None => cut_to_width(&rest, max_cols),
    }
}
/// A child's result in up to three lines of `width` columns, the last ending in `…` when more
/// was cut. A JSON reply gives its verdict; a failure leads with what went wrong, and a failed
/// JSON reply that says why keeps that reason on its own line under the verdict.
fn card_result(row: &SubagentRow, width: u16) -> Vec<String> {
    let reported = row
        .summary
        .as_deref()
        .filter(|summary| !summary.trim().is_empty())
        .or_else(|| {
            row.activity
                .iter()
                .rev()
                .find(|entry| entry.kind == talaria_core::subagents::ActivityKind::Summary)
                .map(|entry| entry.text.as_str())
        })
        .unwrap_or_default();
    let json = json_body(reported);
    let failed = matches!(row.state, RowState::Failed(_) | RowState::Interrupted);
    if failed && let Some((_, reason)) = json.and_then(|body| json_field(body, &REASON_KEYS)) {
        let mut lines: Vec<String> = json
            .and_then(json_verdict)
            .map(|verdict| cut_to_width(&verdict, width))
            .into_iter()
            .collect();
        let reason = format!("{}: {}", status(row), one_line(&reason));
        lines.extend(wrapped_at_most(
            &reason,
            width,
            CARD_RESULT_LINES - lines.len(),
        ));
        return lines;
    }
    let result = match json {
        Some(body) => json_verdict(body).unwrap_or_else(|| "JSON result".to_owned()),
        None => one_line(reported),
    };
    let text = match row.state {
        RowState::Completed => result,
        _ if failed && !result.is_empty() => format!("{}: {result}", status(row)),
        _ => status(row).into_owned(),
    };
    if text.is_empty() {
        return Vec::new();
    }
    wrapped_at_most(&text, width, CARD_RESULT_LINES)
}
/// Text made safe to draw, with every run of whitespace one space.
fn one_line(text: &str) -> String {
    literal(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
/// `text` word-wrapped to `width`, kept to `most` lines; the last ends in `…` when more was cut.
fn wrapped_at_most(text: &str, width: u16, most: usize) -> Vec<String> {
    let mut lines = word_wrapped(text, width);
    if lines.len() > most {
        lines.truncate(most);
        if let Some(last) = lines.last_mut() {
            *last = cut_to_width(&format!("{last}…"), width);
        }
    }
    lines
}
/// JSON keys that say how a child's task went, most telling first.
const VERDICT_KEYS: [&str; 5] = ["verdict", "status", "result", "outcome", "summary"];
/// JSON keys that say why a child's task failed, most telling first.
const REASON_KEYS: [&str; 3] = ["error", "reason", "message"];
/// The JSON a reply holds, without a Markdown fence. `None` for text that is not JSON.
///
/// Hermes cuts a summary to 500 characters, so a JSON reply arrives as broken JSON and its
/// first line is just `{`; the keys are read from the text that arrived.
fn json_body(summary: &str) -> Option<&str> {
    let trimmed = summary.trim_start();
    let body = match trimmed.strip_prefix("```") {
        Some(fence) => fence
            .split_once('\n')
            .map_or("", |(_, rest)| rest)
            .trim_start(),
        None => trimmed,
    };
    looks_like_json(body).then_some(body)
}
/// `verdict: pass`, from the first sentence of the first verdict key a JSON reply has.
fn json_verdict(body: &str) -> Option<String> {
    let (key, text) = json_field(body, &VERDICT_KEYS)?;
    let text = literal(&first_sentence(&text));
    (!text.is_empty()).then(|| format!("{key}: {text}"))
}
/// Whether text opens like a JSON object or array, not a bracketed tag such as `[PASS]`.
fn looks_like_json(body: &str) -> bool {
    let Some(first) = body.chars().next() else {
        return false;
    };
    let after = body[first.len_utf8()..].trim_start();
    match first {
        '{' => after.is_empty() || after.starts_with(['"', '}']),
        '[' => {
            after.is_empty()
                || after.starts_with(['{', '[', '"', ']', '-'])
                || after.starts_with(|c: char| c.is_ascii_digit())
                || ["true", "false", "null"].iter().any(|word| {
                    after.starts_with(word)
                        && !after[word.len()..].starts_with(char::is_alphanumeric)
                })
        }
        _ => false,
    }
}
pub(super) fn first_sentence(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let end = line
        .char_indices()
        .find(|&(at, c)| {
            matches!(c, '.' | '!' | '?')
                && line[at + c.len_utf8()..].starts_with(char::is_whitespace)
        })
        .map_or(line.len(), |(at, c)| at + c.len_utf8());
    line[..end].to_owned()
}
/// The first of `keys` at the top level of a JSON object that may be cut short, with its value
/// as text, unsanitized. Only a string, number or flag that is not empty counts.
fn json_field<'k>(body: &str, keys: &[&'k str]) -> Option<(&'k str, String)> {
    if !body.starts_with('{') {
        return None;
    }
    let found = top_level_keys(body);
    keys.iter().find_map(|wanted| {
        let (_, at) = found.iter().find(|(key, _)| key == wanted)?;
        let value = serde_json::Deserializer::from_str(&body[*at..])
            .into_iter::<serde_json::Value>()
            .next()?
            .ok()?;
        let text = match value {
            serde_json::Value::String(text) => text,
            serde_json::Value::Number(number) => number.to_string(),
            serde_json::Value::Bool(flag) => flag.to_string(),
            _ => return None,
        };
        (!text.trim().is_empty()).then_some((*wanted, text))
    })
}
/// Each key of the outermost object with the offset just after its colon.
fn top_level_keys(text: &str) -> Vec<(String, usize)> {
    let mut keys = Vec::new();
    let mut depth = 0usize;
    let mut chars = text.char_indices();
    while let Some((at, c)) = chars.next() {
        match c {
            '{' | '[' => depth += 1,
            '}' | ']' => depth = depth.saturating_sub(1),
            '"' => {
                let mut escaped = false;
                let mut end = None;
                for (to, d) in chars.by_ref() {
                    if escaped {
                        escaped = false;
                    } else if d == '\\' {
                        escaped = true;
                    } else if d == '"' {
                        end = Some(to);
                        break;
                    }
                }
                let Some(end) = end else { break };
                if depth == 1
                    && let Some(rest) = text[end + 1..].trim_start().strip_prefix(':')
                {
                    keys.push((text[at + 1..end].to_owned(), text.len() - rest.len()));
                }
            }
            _ => {}
        }
    }
    keys
}
pub fn format_elapsed(seconds: f64) -> String {
    let s = if seconds.is_finite() {
        seconds.max(0.0) as u64
    } else {
        0
    };
    if s < 60 {
        format!("{s}s")
    } else if s < 3600 {
        format!("{}m {:02}s", s / 60, s % 60)
    } else {
        format!("{}h {:02}m", s / 3600, (s % 3600) / 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn panel() -> AgentsPanel {
        AgentsPanel::new(RowKey {
            profile: "fixture".into(),
            session_id: "session".into(),
        })
    }

    #[test]
    fn pane_target_uses_the_selected_child_session_and_its_owners_profile() {
        use talaria_core::subagents::{SubagentEvent, SubagentEventKind};
        let mut tree = SubagentTree::new();
        let mut event = SubagentEvent {
            kind: SubagentEventKind::Start,
            payload: serde_json::from_value(serde_json::json!({
                "subagent_id": "child", "goal": "child task", "task_index": 0, "task_count": 1
            }))
            .expect("contract payload"),
        };
        let now = Clock {
            mono_ms: 1,
            wall_s: 1.0,
        };
        tree.apply(&event, now);
        let mut panel = panel();
        assert_eq!(panel.pane_target(&tree), None);
        event.payload.child_session_id = Some("local-child".to_owned());
        tree.apply(&event, now);
        let target = Some((
            RowKey {
                profile: "fixture".to_owned(),
                session_id: "local-child".to_owned(),
            },
            "child task".to_owned(),
        ));
        assert_eq!(panel.pane_target(&tree), target);
        panel.handle(Action::AgentsDetail, &tree);
        assert_eq!(panel.pane_target(&tree), target);
        panel.handle(Action::AgentsTail, &tree);
        assert_eq!(panel.pane_target(&tree), target);
        panel.handle(Action::AgentsPause, &tree);
        assert_eq!(panel.pane_target(&tree), None);
    }

    #[test]
    fn pause_answers_are_explicit_and_pause_state_resumes_directly() {
        let tree = SubagentTree::new();
        let mut panel = panel();
        panel.handle(Action::AgentsPause, &tree);
        panel.type_char('z');
        assert!(panel.take_pending_action().is_none());
        assert_eq!(panel.mode(), PanelMode::ConfirmPause);
        panel.type_char('Y');
        assert_eq!(
            panel.take_pending_action(),
            Some(SubagentAction::ConfirmPause(true))
        );
        assert_eq!(panel.mode(), PanelMode::List);
        panel.set_spawning(Spawning::Paused(None), None);
        assert_eq!(
            panel.handle(Action::AgentsPause, &tree),
            Some(SubagentAction::Resume)
        );
    }

    #[test]
    fn stop_all_arm_expires_and_close_is_an_intent() {
        let tree = SubagentTree::new();
        let mut panel = panel();
        assert_eq!(
            panel.handle(Action::AgentsStopAll, &tree),
            Some(SubagentAction::StopAll)
        );
        panel.tick(3001);
        assert_eq!(
            panel.handle(Action::AgentsStopAll, &tree),
            Some(SubagentAction::StopAll)
        );
        assert_eq!(
            panel.handle(Action::AgentsStopAll, &tree),
            Some(SubagentAction::ConfirmStopAll)
        );
        panel.handle(Action::AgentsBack, &tree);
        assert!(panel.take_close_request());
        assert!(!panel.take_close_request());
    }

    #[test]
    fn footer_uses_rebound_keys_and_omits_unbound_actions() {
        let mut bindings = BTreeMap::new();
        bindings.insert("agents_stop".into(), vec!["ctrl+x".into()]);
        bindings.insert("agents_steer".into(), vec![]);
        let (map, notices) = KeyMap::from_entries(&bindings);
        assert!(notices.is_empty());
        let mut panel = panel();
        panel.set_keymap(&map);
        assert!(panel.footer().contains("Ctrl+X stop"));
        assert!(!panel.footer().contains("steer"));
    }

    /// What a card shows for a completed child's reply, when the reply is JSON.
    fn verdict(summary: &str) -> Option<String> {
        json_body(summary).map(|body| json_verdict(body).unwrap_or_else(|| "JSON result".into()))
    }

    #[test]
    fn json_verdict_reads_verdict_from_truncated_json() {
        let cut = "{\n  \"item\": \"alpha\",\n  \"verdict\": \"pass\",\n  \"evidence\": [\"cut mid";
        assert_eq!(verdict(cut).as_deref(), Some("verdict: pass"));
        let fenced = "```json\n{\"verdict\": \"fail\", \"why\": \"x";
        assert_eq!(verdict(fenced).as_deref(), Some("verdict: fail"));
    }

    #[test]
    fn json_verdict_prefers_keys_in_order_and_ignores_nested_ones() {
        let both = r#"{"status": "ok", "verdict": "pass"}"#;
        assert_eq!(verdict(both).as_deref(), Some("verdict: pass"));
        let status = r#"{"result": "done", "status": "ok"}"#;
        assert_eq!(verdict(status).as_deref(), Some("status: ok"));
        let nested = r#"{"detail": {"verdict": "pass"}, "notes": "cut"#;
        assert_eq!(verdict(nested).as_deref(), Some("JSON result"));
        let number = r#"{"result": 3, "x": "#;
        assert_eq!(verdict(number).as_deref(), Some("result: 3"));
    }

    #[test]
    fn json_verdict_without_known_key_says_json_result() {
        assert_eq!(
            verdict("{\n  \"problem_id\": \"p-vs-np\",\n  \"notes\": \"cut").as_deref(),
            Some("JSON result")
        );
        assert_eq!(verdict("{").as_deref(), Some("JSON result"));
        assert_eq!(verdict("[1, 2").as_deref(), Some("JSON result"));
        assert_eq!(
            verdict(r#"{"verdict": "cut mid wor"#).as_deref(),
            Some("JSON result")
        );
    }

    #[test]
    fn first_sentence_ends_at_a_stop_before_a_space() {
        assert_eq!(
            first_sentence("Found the file. Then I read it.\nSecond line"),
            "Found the file."
        );
        assert_eq!(first_sentence("\n\nRead it twice"), "Read it twice");
        assert_eq!(
            first_sentence("Version 1.2 works fine"),
            "Version 1.2 works fine"
        );
        assert_eq!(first_sentence(""), "");
    }

    #[test]
    fn json_verdict_leaves_plain_text_that_starts_with_a_bracket() {
        for plain in [
            "[PASS] all green. More",
            "[README](README.md) updated with the new flags.",
            "[todo] wire it up. Later",
            "{note} kept. Next",
            "Wrote the poem.",
        ] {
            assert_eq!(verdict(plain), None, "{plain}");
        }
        assert_eq!(verdict("[true, false]").as_deref(), Some("JSON result"));
        assert_eq!(verdict("[ {\"a\": 1}").as_deref(), Some("JSON result"));
    }

    #[test]
    fn footer_groups_hints() {
        let panel = panel();
        assert_eq!(
            panel.footer(),
            "Enter tail · d detail · o new pane   e steer · x stop · X stop all · p pause spawns   Tab session · Esc close"
        );
    }
}
