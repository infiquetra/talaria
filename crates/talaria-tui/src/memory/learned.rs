//! The Learned tab: what Hermes keeps about the person, and the page to correct it.

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Clear, Paragraph, Widget},
};
use talaria_core::memory::{
    CompareLine, LearnedBody, LearnedHint, LearnedKey, LearnedQuestion, LearnedRow, LearnedView,
};

use super::{MIN_HEIGHT, MIN_WIDTH, column, right_column, tabs, too_small};
use crate::{
    chrome,
    history::word_wrapped,
    keys::{Key, KeyCode, KeyKind, KeyMap},
    theme::surfaces::{Token, ViewStyles, tokens as t},
};

/// The width from which an entry and its facts share one row.
const ONE_ROW: u16 = 100;
/// Columns before the title of an entry: the mark and its kind.
const KIND: usize = 10;

/// What is drawn: fixed rows at the top and the bottom, and a part between them that scrolls.
struct Page {
    top: Vec<Line<'static>>,
    middle: Vec<Line<'static>>,
    bottom: Vec<Line<'static>>,
    /// The first row of the middle that is shown.
    first: usize,
    /// How many rows of the middle fit.
    room: usize,
}

/// Draw the tab, with the keys that `map` has for it now.
pub fn draw_learned(
    view: &LearnedView,
    map: &KeyMap,
    area: Rect,
    buf: &mut Buffer,
    views: &ViewStyles,
) {
    Clear.render(area, buf);
    views.finish(area, buf, t::LIST_BACKGROUND, true);
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        too_small(area, buf);
        return;
    }
    let page = page(view, map, area, views);
    let rows = page
        .top
        .into_iter()
        .chain(page.middle.into_iter().skip(page.first).take(page.room));
    for (y, line) in (area.y..area.bottom()).zip(rows) {
        Paragraph::new(line).render(Rect::new(area.x, y, area.width, 1), buf);
    }
    let start = area.bottom() - u16::try_from(page.bottom.len()).unwrap_or(area.height);
    for (y, line) in (start.max(area.y)..area.bottom()).zip(page.bottom) {
        Paragraph::new(line).render(Rect::new(area.x, y, area.width, 1), buf);
    }
}

/// Translate a key on the tab. A long text scrolls by the rows it has at this size.
#[must_use]
pub fn route_learned(
    view: &LearnedView,
    map: &KeyMap,
    key: &Key,
    area: Rect,
) -> Option<LearnedKey> {
    if key.kind == KeyKind::Release {
        return None;
    }
    let plain = !(key.mods.ctrl || key.mods.alt || key.mods.super_key || key.mods.other);
    if view.question.is_some() {
        if !plain {
            return None;
        }
        return match key.code {
            KeyCode::Left => Some(LearnedKey::Left),
            KeyCode::Right => Some(LearnedKey::Right),
            KeyCode::Tab => Some(LearnedKey::Tab),
            KeyCode::Enter => Some(LearnedKey::Open),
            KeyCode::Esc => Some(LearnedKey::Close),
            _ => None,
        };
    }
    let action = map.resolve_learned(key);
    let scrolls = matches!(
        view.body,
        LearnedBody::Text { .. } | LearnedBody::Compare { .. }
    );
    if !scrolls {
        return action.or_else(|| (plain && key.code == KeyCode::Tab).then_some(LearnedKey::Tab));
    }
    let page = page(view, map, area, &ViewStyles::default());
    let last = page.middle.len().saturating_sub(page.room);
    let step = page.room.saturating_sub(1).max(1);
    let first = page.first;
    Some(LearnedKey::Scroll(match (action, key.code) {
        (Some(LearnedKey::Up), _) => first.saturating_sub(1),
        (Some(LearnedKey::Down), _) => (first + 1).min(last),
        (Some(action), _) => return Some(action),
        (None, KeyCode::PageUp) if plain => first.saturating_sub(step),
        (None, KeyCode::PageDown | KeyCode::Char(' ')) if plain => (first + step).min(last),
        (None, KeyCode::Home) if plain => 0,
        (None, KeyCode::End) if plain => last,
        _ => return None,
    }))
}

fn page(view: &LearnedView, map: &KeyMap, area: Rect, views: &ViewStyles) -> Page {
    let style = |token| views.style(token, Style::default());
    let wrapped = |text: &str, token: Token| -> Vec<Line<'static>> {
        word_wrapped(text, area.width)
            .into_iter()
            .map(|row| Line::styled(row, style(token)))
            .collect()
    };
    let title = format!("Memory · profile {}", view.profile);
    let mut top = vec![tabs(views, true, &title, area.width)];
    let mut middle = Vec::new();
    let mut first = 0;
    // The rows of the selected entry, which have to stay in sight.
    let mut selected = None;
    if let Some(question) = &view.question {
        top.push(Line::default());
        middle = question_rows(question, area.width, views);
    } else {
        let (about, warning) = match &view.body {
            LearnedBody::Message(text) => (text, None),
            LearnedBody::List { about, warning, .. } | LearnedBody::Text { about, warning, .. } => {
                (about, *warning)
            }
            LearnedBody::Compare { about, .. } => (about, None),
        };
        top.extend(wrapped(about, t::LIST_HEADER));
        for text in warning.into_iter().chain(view.note.as_deref()) {
            top.extend(wrapped(text, t::DIALOG_WARNING));
        }
        top.push(chrome::divider(
            views,
            area.width,
            t::LIST_DIVIDER,
            Style::default(),
        ));
        match &view.body {
            LearnedBody::Message(_) => {}
            LearnedBody::List {
                rows, selected: at, ..
            } => {
                for (index, row) in rows.iter().enumerate() {
                    let start = middle.len();
                    middle.extend(entry_rows(row, index == *at, area.width, views));
                    if index == *at {
                        selected = Some(start..middle.len());
                    }
                }
            }
            LearnedBody::Text { text, offset, .. } => {
                middle = wrapped(text.as_str(), t::LIST_ROW);
                first = *offset;
            }
            LearnedBody::Compare {
                why,
                both,
                lines,
                offset,
                ..
            } => {
                for text in why {
                    middle.extend(wrapped(text, t::LIST_ROW));
                }
                middle.push(Line::default());
                if *both {
                    middle.extend(wrapped(
                        "- what Hermes has now    + your text",
                        t::LIST_MUTED,
                    ));
                }
                for line in lines {
                    middle.extend(compare_rows(line, area.width, views));
                }
                first = *offset;
            }
        }
    }
    let shown = usize::from(area.height);
    let mut bottom = hint_rows(view, map, area.width, views);
    let mut room = shown.saturating_sub(top.len() + bottom.len());
    let scrolls = view.question.is_none() && selected.is_none();
    if scrolls && middle.len() > room {
        room = room.saturating_sub(1);
        first = first.min(middle.len().saturating_sub(room));
        let place = format!(
            "Rows {} to {} of {}",
            first + 1,
            (first + room).min(middle.len()),
            middle.len()
        );
        bottom.insert(0, Line::styled(place, style(t::LIST_MUTED)));
    } else if let Some(rows) = selected {
        first = rows.end.saturating_sub(room).min(rows.start);
    } else {
        first = 0;
    }
    Page {
        top,
        middle,
        bottom,
        first,
        room,
    }
}

fn entry_rows(
    row: &LearnedRow,
    selected: bool,
    width: u16,
    views: &ViewStyles,
) -> Vec<Line<'static>> {
    let token = if selected {
        t::LIST_SELECTED
    } else {
        t::LIST_ROW
    };
    let fallback = if selected {
        Style::default().add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };
    let style = views.style(token, fallback);
    let mark = if selected { ">" } else { " " };
    let start = format!("{mark} {}", column(row.kind, KIND - 2));
    let cells = usize::from(width);
    if width >= ONE_ROW {
        let facts = (cells / 2).min(52);
        return vec![Line::styled(
            format!(
                "{start}{} {}",
                column(row.title.as_str(), cells - KIND - facts - 1),
                right_column(&row.facts, facts)
            ),
            style,
        )];
    }
    vec![
        Line::styled(
            format!("{start}{}", column(row.title.as_str(), cells - KIND)),
            style,
        ),
        Line::styled(
            format!("{}{}", " ".repeat(KIND), column(&row.facts, cells - KIND)),
            style,
        ),
    ]
}

fn compare_rows(line: &CompareLine, width: u16, views: &ViewStyles) -> Vec<Line<'static>> {
    let (mark, text, token) = match line {
        CompareLine::Equal(count) => {
            let lines = if *count == 1 { "line" } else { "lines" };
            return vec![Line::styled(
                format!("  … {count} equal {lines}"),
                views.style(t::LIST_MUTED, Style::default()),
            )];
        }
        CompareLine::Both(text) => ("  ", text, t::LIST_ROW),
        CompareLine::Hermes(text) => ("- ", text, t::LIST_ROW),
        CompareLine::Yours(text) => ("+ ", text, t::LIST_SELECTED),
    };
    let style = views.style(token, Style::default());
    // A mark on every row keeps a long line readable where no colour tells the two apart.
    word_wrapped(text.as_str(), width.saturating_sub(2))
        .into_iter()
        .map(|row| Line::styled(format!("{mark}{row}"), style))
        .collect()
}

fn question_rows(question: &LearnedQuestion, width: u16, views: &ViewStyles) -> Vec<Line<'static>> {
    let row = |text: String, token| Line::styled(text, views.style(token, Style::default()));
    let mut rows = Vec::new();
    for text in &question.lines {
        rows.extend(
            word_wrapped(text, width)
                .into_iter()
                .map(|text| row(text, t::LIST_ROW)),
        );
    }
    let mark = |index| {
        if question.selected == index {
            "> "
        } else {
            "  "
        }
    };
    rows.push(Line::default());
    rows.push(row(
        format!(
            "{}[ {} ]  {}[ {} ]",
            mark(0),
            question.buttons[0],
            mark(1),
            question.buttons[1]
        ),
        t::LIST_SELECTED,
    ));
    // The answer stands above the text, so that no text, however long, can push it away.
    rows.push(Line::default());
    rows.push(row("The text begins:".into(), t::LIST_MUTED));
    rows.extend(
        word_wrapped(question.start.as_str(), width.saturating_sub(2))
            .into_iter()
            .map(|text| row(format!("  {text}"), t::LIST_ROW)),
    );
    rows
}

/// The keys at the bottom, on as many rows as they need.
fn hint_rows(
    view: &LearnedView,
    map: &KeyMap,
    width: u16,
    views: &ViewStyles,
) -> Vec<Line<'static>> {
    let mut rows: Vec<String> = Vec::new();
    for (hint, does) in &view.hints {
        let Some(key) = hint_key(*hint, map) else {
            continue;
        };
        let hint = format!("{key} {does}");
        match rows.last_mut() {
            Some(row) if Span::raw(format!("{row} · {hint}")).width() <= usize::from(width) => {
                row.push_str(" · ");
                row.push_str(&hint);
            }
            _ => rows.push(hint),
        }
    }
    rows.iter()
        .map(|row| chrome::hints(views, row, t::LIST_MUTED, Style::default()))
        .collect()
}

/// The key of a hint, or `None` where the person took it away.
fn hint_key(hint: LearnedHint, map: &KeyMap) -> Option<String> {
    let label = |action| map.learned_label(action);
    match hint {
        LearnedHint::Open => label(LearnedKey::Open),
        LearnedHint::Edit => label(LearnedKey::Edit),
        LearnedHint::Delete => label(LearnedKey::Delete),
        LearnedHint::Reload => label(LearnedKey::Reload),
        LearnedHint::Copy => label(LearnedKey::Copy),
        LearnedHint::Save => label(LearnedKey::Save),
        LearnedHint::Close => label(LearnedKey::Close),
        LearnedHint::Scroll => Some(match (label(LearnedKey::Up), label(LearnedKey::Down)) {
            (Some(up), Some(down)) => format!("{up}/{down}"),
            _ => "PageUp/PageDown".into(),
        }),
        LearnedHint::NextTab => Some("Tab".into()),
        LearnedHint::Choose => Some("←/→".into()),
        LearnedHint::Answer => Some("Enter".into()),
        LearnedHint::Cancel => Some("Esc".into()),
    }
}
