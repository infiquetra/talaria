use super::{WorkflowTheme, agent_status, subagent_status};
use crate::theme::surfaces::{ViewStyles, tokens, workflow_focus_title};
use crate::work_map::Card;
pub(super) use crate::work_map::Map;
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};
use std::collections::HashMap;
use talaria_core::subagents::RowState;
use talaria_workflow::progress::{
    AgentState, RunState,
    live::{NodeKey, ProgressKey, ProgressState, VisibleNode},
};

const MIN_CARD_WIDTH: u16 = 19;

impl<'a> Map<'a, NodeKey> {
    pub(super) fn new(panel: Rect, state: &ProgressState, rows: &'a [VisibleNode]) -> Self {
        let mut ancestors: Vec<usize> = Vec::new();
        let mut seen = HashMap::with_capacity(rows.len());
        let parents = rows.iter().enumerate().map(|(index, row)| {
            while ancestors
                .last()
                .is_some_and(|&i| rows[i].depth >= row.depth)
            {
                ancestors.pop();
            }
            let parent = match &row.key {
                // The outline caps indentation. Keep the actual parent edge at deeper levels.
                NodeKey::Subagent { key, id } => {
                    let parent = state
                        .progress
                        .agent(key)
                        .and_then(|agent| agent.subagents.get(id))
                        .and_then(|sub| sub.parent_id.as_ref())
                        .and_then(|id| {
                            seen.get(&NodeKey::Subagent {
                                key: key.clone(),
                                id: id.clone(),
                            })
                        });
                    parent
                        .or_else(|| seen.get(&NodeKey::Agent(key.clone())))
                        .copied()
                }
                _ => ancestors.last().copied(),
            };
            ancestors.push(index);
            seen.insert(&row.key, index);
            (&row.key, parent)
        });
        let selected = rows.iter().position(|row| row.key == state.selection);
        Self::from_parents(panel, parents, selected, MIN_CARD_WIDTH)
    }
}

impl Map<'_, NodeKey> {
    pub(super) fn click(&self, position: Position) -> Option<ProgressKey> {
        let key = self.key(self.hit(position)?);
        (key != &NodeKey::Run).then(|| ProgressKey::SelectNode(key.clone()))
    }

    pub(super) fn vertical_key(&self, key: ProgressKey) -> ProgressKey {
        let Some(selected) = self.selected().filter(|&i| self.key(i) != &NodeKey::Run) else {
            return key;
        };
        let target = self.vertical(key == ProgressKey::Up).unwrap_or(selected);
        ProgressKey::SelectNode(self.key(target).clone())
    }

    pub(super) fn draw(
        &self,
        state: &ProgressState,
        theme: &WorkflowTheme,
        styles: Option<&ViewStyles>,
        buf: &mut Buffer,
    ) {
        let alone = if state.collapsed.contains(&NodeKey::Run) {
            "everything is collapsed · → expands".to_owned()
        } else if state.filter != Default::default() {
            format!(
                "no agents match the {} filter · f changes it",
                state.filter.as_str()
            )
        } else {
            "No agents recorded".into()
        };
        self.draw_tree(
            |_, key| {
                let row = Row::of(state, key);
                let selected = key == &state.selection && key != &NodeKey::Run;
                let tone = row.tone.style(theme, styles);
                let mut card = Card {
                    label: row.label,
                    status: row.status,
                    collapsed: state.collapsed.contains(key),
                    base: theme.normal,
                    border: tone,
                    detail: tone,
                    ..Card::default()
                };
                if selected {
                    focus_card(&mut card, tone, theme, styles);
                }
                card
            },
            Some(&alone),
            theme,
            styles,
            buf,
        );
    }
}

/// Make a card the one in focus. `tone` is the colour of its state.
pub(super) fn focus_card(
    card: &mut Card,
    tone: Style,
    theme: &WorkflowTheme,
    styles: Option<&ViewStyles>,
) {
    card.selected = true;
    card.base = workflow_focus_title(theme.normal, theme.selected);
    let focus = styles.map_or(theme.normal, |view| {
        view.style(tokens::WORKFLOW_PLAN_FOCUSED, theme.normal)
    });
    card.border = Style {
        fg: focus.fg,
        ..theme.normal
    }
    .add_modifier(Modifier::BOLD);
    card.detail = tone.remove_modifier(Modifier::REVERSED);
    if let Some(fill) = styles.and_then(|view| view.workflow_focus_fill(tone, card.base)) {
        card.detail = card.detail.bg(fill);
    }
}

#[derive(Clone, Copy)]
pub(super) enum Tone {
    Normal,
    Muted,
    Success,
    Running,
    Warning,
    Failure,
}

impl Tone {
    pub(super) fn style(self, theme: &WorkflowTheme, styles: Option<&ViewStyles>) -> Style {
        use Tone::{Failure, Muted, Running, Success, Warning};
        let fallback = match self {
            Muted => theme.muted,
            Running | Success | Tone::Normal => theme.normal,
            Warning | Failure => theme.warning,
        };
        let token = match self {
            Tone::Normal => return theme.normal,
            Muted => tokens::WORKFLOW_METADATA,
            Success => tokens::LIST_SUCCESS,
            Running => tokens::LIST_RUNNING,
            Warning => tokens::WORKFLOW_WARNING,
            Failure => tokens::LIST_ERROR,
        };
        styles.map_or(fallback, |view| view.style(token, fallback))
    }
}

/// The sign and the colour of a run's state.
pub(super) fn run_mark(state: RunState) -> (char, Tone) {
    match state {
        RunState::Running => ('◐', Tone::Running),
        RunState::Completed => ('✓', Tone::Success),
        RunState::CompletedWithFailures | RunState::BudgetExhausted => ('!', Tone::Warning),
        RunState::Failed | RunState::Aborted => ('✗', Tone::Failure),
    }
}

pub(super) struct Row {
    pub(super) label: String,
    pub(super) status: String,
    pub(super) tone: Tone,
}

impl Row {
    pub(super) fn of(state: &ProgressState, key: &NodeKey) -> Self {
        use Tone::{Failure, Muted, Running, Success, Warning};
        let (label, status, tone) = match key {
            NodeKey::Run => {
                let run = &state.progress.run;
                let (glyph, tone) = run_mark(run.state);
                (
                    run.name.clone(),
                    format!("{glyph} {}", run.state.as_str()),
                    tone,
                )
            }
            NodeKey::Phase { path, title } => {
                let phase = state
                    .progress
                    .phases
                    .iter()
                    .find(|p| &p.workflow_path == path && &p.title == title);
                let (status, tone) = phase.map_or(("Phase".to_owned(), Muted), |phase| {
                    let c = &phase.counts;
                    if phase.assignment.is_some() && c.total == 0 {
                        return ("◇ Not started".into(), Muted);
                    }
                    let attention = c.failed + c.needs_you + c.ended;
                    let mark = if attention > 0 { "!" } else { "◇" };
                    (
                        format!("{mark} Phase · {}/{} done", c.done, c.total),
                        if attention > 0 { Warning } else { Muted },
                    )
                });
                (title.clone(), status, tone)
            }
            NodeKey::Child(path) => {
                let label = state
                    .progress
                    .children
                    .iter()
                    .find(|child| &child.workflow_path == path)
                    .map_or_else(String::new, |child| child.name.clone());
                (label, "◇ Child workflow".into(), Muted)
            }
            NodeKey::Agent(key) => {
                let Some(agent) = state.progress.agent(key) else {
                    return Self {
                        label: String::new(),
                        status: String::new(),
                        tone: Muted,
                    };
                };
                let (glyph, status) = agent_status(agent);
                let tone = match agent.state {
                    AgentState::Done
                        if agent.cut_short.is_none() && agent.guardrail_halt.is_none() =>
                    {
                        Success
                    }
                    AgentState::Running | AgentState::Stopping => Running,
                    AgentState::Failed if !agent.stopped => Failure,
                    AgentState::Unknown
                    | AgentState::Waiting
                    | AgentState::Ended
                    | AgentState::Done => Warning,
                    _ => Muted,
                };
                let mut status = format!("{glyph} {status}");
                if agent.state == AgentState::Running
                    && let Some(note) = agent.progress_note()
                {
                    status.push_str(&format!(" · {note}"));
                }
                (agent.label.clone(), status, tone)
            }
            NodeKey::Subagent { key, id } => {
                let Some(row) = state
                    .progress
                    .agent(key)
                    .and_then(|agent| agent.subagents.get(id))
                else {
                    return Self {
                        label: String::new(),
                        status: String::new(),
                        tone: Muted,
                    };
                };
                let stopping = state.subagent_stopping(key, id);
                let (glyph, status) = subagent_status(&row.state, stopping);
                let tone = if stopping {
                    Running
                } else {
                    match row.state {
                        RowState::Completed => Success,
                        RowState::Running => Running,
                        RowState::Failed(_) => Failure,
                        RowState::Interrupted | RowState::Gone => Warning,
                        RowState::Queued => Muted,
                    }
                };
                (row.goal.clone(), format!("{glyph} {status}"), tone)
            }
        };
        Self {
            label,
            status,
            tone,
        }
    }
}
