//! The private, modal view of a profile's saved approvals.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Clear, Widget};
use talaria_core::permissions::permission_rules::{Phase, Rule, RulesKey, RulesView, Unavailable};
use talaria_core::text::sanitize;
use unicode_segmentation::UnicodeSegmentation;

use crate::chrome;
use crate::history::{grapheme_width, wrap_lines};
use crate::keys::{Key, KeyCode, KeyKind, Mods};
use crate::theme::surfaces::{ViewStyles, tokens};

pub fn handle_key(key: Key) -> Option<RulesKey> {
    if key.kind != KeyKind::Press {
        return None;
    }
    if key.mods
        == (Mods {
            ctrl: true,
            ..Mods::default()
        })
        && key.code == KeyCode::Char('c')
    {
        return Some(RulesKey::Interrupt);
    }
    if key.mods != Mods::default() {
        return None;
    }
    Some(match key.code {
        KeyCode::Up | KeyCode::Char('k') => RulesKey::Up,
        KeyCode::Down | KeyCode::Char('j') => RulesKey::Down,
        KeyCode::Char('x') | KeyCode::Delete => RulesKey::Remove,
        KeyCode::Char('r') => RulesKey::Reload,
        KeyCode::Char('q') => RulesKey::Quit,
        KeyCode::Esc => RulesKey::Escape,
        KeyCode::Enter => RulesKey::Enter,
        _ => return None,
    })
}

pub fn render(view: &RulesView, area: Rect, buf: &mut Buffer) {
    render_themed(view, area, buf, &ViewStyles::default());
}

const CAVEAT: &str =
    "Removal applies now to all sessions. Prior grants last until each session ends.";
const GUIDANCE: &str = "Blocked rules are read-only here. Edit them in /config.";

pub fn render_themed(view: &RulesView, area: Rect, buf: &mut Buffer, theme: &ViewStyles) {
    if area.is_empty() {
        return;
    }
    Clear.render(area, buf);
    let header = theme.style(
        tokens::LIST_HEADER,
        Style::new().add_modifier(Modifier::BOLD),
    );
    let muted = theme.style(tokens::LIST_MUTED, Style::default());
    let warning = theme.style(
        tokens::LIST_WARNING,
        Style::new().add_modifier(Modifier::BOLD),
    );
    let mut rows = vec![chrome::header(
        theme,
        &format!(
            "Saved approval rules · Profile {}",
            sanitize(view.profile())
        ),
        tokens::LIST_HEADER,
        Style::new().add_modifier(Modifier::BOLD),
    )];
    let mut selected_row = None;
    let footer =
        match &view.phase {
            Phase::Loading => {
                rows.push(Line::styled(
                    "Reading saved rules…",
                    theme.style(tokens::LIST_EMPTY, Style::default()),
                ));
                "Esc / q / Ctrl+C close"
            }
            Phase::Unavailable(reason) => {
                rows.push(Line::styled(reason.text(), warning));
                if matches!(reason, Unavailable::Remote | Unavailable::NoSession) {
                    "Esc / q / Ctrl+C close"
                } else {
                    "r reload   Esc / q / Ctrl+C close"
                }
            }
            Phase::Writing { .. } => {
                rows.push(Line::styled(
                    "Removing rule and checking the saved list…",
                    muted,
                ));
                ""
            }
            Phase::List | Phase::Result(_) => {
                if let Phase::Result(message) = &view.phase {
                    rows.push(Line::styled(message.clone(), header));
                }
                let space = usize::from(area.height).saturating_sub(rows.len() + 5);
                let blocked =
                    view.lists.blocked.len().max(1).min(
                        (space / 2).max(space.saturating_sub(view.lists.allowed.len().max(1))),
                    );
                rows.push(Line::styled(
                    "Always allowed (saved by ‘always’ answers or by hand)",
                    header,
                ));
                let selected = (view.phase == Phase::List).then_some(view.selected);
                selected_row = list(
                    &mut rows,
                    &view.lists.allowed,
                    selected,
                    space - blocked,
                    area.width,
                    theme,
                );
                rows.push(Line::styled("Always blocked", header));
                let _ = list(
                    &mut rows,
                    &view.lists.blocked,
                    None,
                    blocked,
                    area.width,
                    theme,
                );
                rows.push(Line::styled(GUIDANCE, muted));
                rows.push(Line::styled(CAVEAT, warning));
                if view.phase == Phase::List {
                    "↑/↓ or k/j move   x / Delete review   r reload   Esc / q / Ctrl+C close"
                } else {
                    "Enter / Esc back to list"
                }
            }
            Phase::Review => {
                if !review_fits(view, area) {
                    rows.push(Line::styled(
                        "Enlarge the terminal to see the full review.",
                        warning,
                    ));
                    "Esc cancel   Ctrl+C close"
                } else {
                    let count = view.removal_count();
                    rows.push(Line::styled(removal_scope(count), warning));
                    rows.extend(
                        wrapped_rule(view, area.width).into_iter().map(|line| {
                            line.style(theme.style(tokens::LIST_ROW, Style::default()))
                        }),
                    );
                    rows.push(Line::styled("Before", header));
                    rows.extend(
                        view.lists
                            .allowed
                            .iter()
                            .map(|rule| rule_line(rule, false, area.width, theme)),
                    );
                    rows.push(Line::styled("After", header));
                    if count == view.lists.allowed.len() {
                        rows.push(Line::styled("  Empty", muted));
                    } else {
                        rows.extend(
                            view.after()
                                .map(|rule| rule_line(rule, false, area.width, theme)),
                        );
                    }
                    "Enter remove   Esc cancel   Ctrl+C close"
                }
            }
        };
    for ((index, line), y) in rows
        .iter()
        .enumerate()
        .zip(area.top()..area.bottom().saturating_sub(1))
    {
        buf.set_line(area.x, y, line, area.width);
        if selected_row == Some(index) {
            chrome::selected_row(
                buf,
                Rect::new(area.x, y, area.width, 1),
                theme,
                tokens::LIST_SELECTED,
            );
        }
    }
    buf.set_line(
        area.x,
        area.bottom() - 1,
        &chrome::hints(theme, footer, tokens::LIST_MUTED, muted),
        area.width,
    );
    theme.finish(area, buf, tokens::LIST_BACKGROUND, true);
}

fn wrapped_rule(view: &RulesView, width: u16) -> Vec<Line<'static>> {
    let Some(rule) = view.selected_rule() else {
        return Vec::new();
    };
    wrap_lines(vec![Line::raw(format!("“{}”", rule.display()))], width)
}

fn removal_scope(count: usize) -> String {
    let noun = if count == 1 { "entry" } else { "entries" };
    format!("Remove {count} {noun} matching this rule exactly from the allowed list.")
}

/// Never accept Enter when the terminal cannot show the review and its scope together.
pub fn review_fits(view: &RulesView, area: Rect) -> bool {
    let before = view.lists.allowed.len();
    let count = view.removal_count();
    let after = before - count;
    Line::from(removal_scope(count)).width() <= usize::from(area.width)
        && 5 + wrapped_rule(view, area.width).len() + before + after.max(1)
            <= usize::from(area.height)
}

fn list(
    rows: &mut Vec<Line<'static>>,
    rules: &[Rule],
    selected: Option<usize>,
    room: usize,
    width: u16,
    theme: &ViewStyles,
) -> Option<usize> {
    if rules.is_empty() {
        rows.push(Line::styled(
            "  Empty",
            theme.style(tokens::LIST_EMPTY, Style::default()),
        ));
        return None;
    }
    let visible = if rules.len() > room {
        room.saturating_sub(1)
    } else {
        room
    };
    let start = selected
        .unwrap_or(0)
        .saturating_sub(visible.saturating_sub(1));
    let first_row = rows.len();
    for (i, rule) in rules.iter().enumerate().skip(start).take(visible) {
        rows.push(rule_line(rule, selected == Some(i), width, theme));
    }
    if rules.len() > visible {
        rows.push(Line::styled(
            format!("  {} more", rules.len() - visible),
            theme.style(tokens::LIST_MUTED, Style::default()),
        ));
    }
    selected
        .filter(|&index| (start..start.saturating_add(visible).min(rules.len())).contains(&index))
        .map(|index| first_row + index - start)
}

fn rule_line(rule: &Rule, selected: bool, width: u16, theme: &ViewStyles) -> Line<'static> {
    let (prefix, style) = if selected {
        (
            "> ",
            theme.style(
                tokens::LIST_SELECTED,
                Style::new().add_modifier(Modifier::REVERSED),
            ),
        )
    } else {
        ("  ", theme.style(tokens::LIST_ROW, Style::default()))
    };
    let mut text = format!("{prefix}“{}”", rule.display());
    if Line::from(text.as_str()).width() > usize::from(width) {
        let mut remaining = width.saturating_sub(1);
        let end = text.grapheme_indices(true).find_map(|(i, g)| {
            let w = grapheme_width(g);
            if w > remaining {
                return Some(i);
            }
            remaining -= w;
            None
        });
        if let Some(end) = end {
            text.truncate(end);
        }
        text.push('…');
    }
    Line::styled(text, style)
}
