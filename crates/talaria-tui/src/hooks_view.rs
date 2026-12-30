//! The page of the shell hooks: the list, one hook in full, the form of a new one, and the
//! question before a change.

use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Widget};
use talaria_core::hooks::{
    Choice, Draft, Edit, HALF_A_MINUTE, Held, Hook, HooksInput, HooksKey, HooksState,
    NO_FILE_IN_LIST, NOT_SHOWN, Part, Phase, Question, event_text, seconds, takes_tools, visible,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::checklist::cut_to_width;
use crate::chrome;
use crate::history::{grapheme_width, word_wrapped};
use crate::keys::{HooksAction, Key, KeyCode, KeyKind, KeyMap, Mods};
use crate::theme::surfaces::{Token, ViewStyles, tokens};

/// Prose is not longer than this in a row.
const PROSE: u16 = 100;
/// From this width on, a hook has one line.
const WIDE: u16 = 100;
/// Space before each row of an exact text.
const INDENT: &str = "  ";
/// A question needs so many rows of its own on the screen to be read.
const FEWEST: usize = 3;
/// The narrowest page.
const NARROWEST: u16 = 24;

/// Which rows of a long page are on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sight {
    pub top: usize,
    pub room: usize,
    pub total: usize,
}

/// What is on the screen of the details or of the question. Nothing when the terminal is too small
/// for it.
#[must_use]
pub fn sight(state: &HooksState, area: Rect) -> Option<Sight> {
    let (top, below) = match state.phase() {
        Phase::Detail { top } => (*top, 1),
        // Its answers, and the row that says what is missing.
        Phase::Question(question) => (question.top(), choice_rows(question, area.width).len() + 2),
        _ => return None,
    };
    let room = usize::from(area.height).saturating_sub(2 + below);
    if room < FEWEST || area.width < NARROWEST {
        return None;
    }
    let views = ViewStyles::default();
    let total = part_rows(&state.parts(), area.width, &Styles { views: &views }).len();
    Some(Sight {
        top: top.min(total.saturating_sub(room)),
        room,
        total,
    })
}

/// How much of a question has been on the screen, row after row.
#[derive(Debug, Default)]
pub struct Watch {
    /// The question and the width that the rows were counted for.
    of: Option<(u64, u16)>,
    seen: usize,
    whole_since: Option<Instant>,
}

impl Watch {
    /// Take note of what was drawn just now.
    pub fn drawn(&mut self, state: Option<&HooksState>, area: Rect, now: Instant) {
        let shown = state.and_then(|state| match state.phase() {
            Phase::Question(question) => Some((question.number(), sight(state, area)?)),
            _ => None,
        });
        self.note(shown, area.width, now);
    }

    /// Take note of a question, by its number, and of its rows that are on the screen now.
    pub fn note(&mut self, shown: Option<(u64, Sight)>, width: u16, now: Instant) {
        let Some((number, sight)) = shown else {
            *self = Self::default();
            return;
        };
        let of = Some((number, width));
        if self.of != of {
            *self = Self {
                of,
                ..Self::default()
            };
        }
        if sight.top <= self.seen {
            self.seen = self.seen.max(sight.top + sight.room);
        }
        if self.seen >= sight.total {
            self.whole_since.get_or_insert(now);
        }
    }

    /// Whether an answer counts: every row was on the screen for `read`, and the key before this
    /// one is at least `pause` ago.
    pub fn answer(
        &self,
        before: Option<Instant>,
        now: Instant,
        read: Duration,
        pause: Duration,
    ) -> Result<(), Held> {
        let Some(since) = self.whole_since else {
            return Err(Held::Unseen);
        };
        let is_hasty = now < since + read || before.is_some_and(|before| now < before + pause);
        if is_hasty { Err(Held::Hasty) } else { Ok(()) }
    }
}

/// What a key does here. An Enter in the question still has to pass [`Watch::answer`].
#[must_use]
pub fn handle_key(state: &HooksState, key: Key, area: Rect, keymap: &KeyMap) -> Option<HooksInput> {
    if key.kind == KeyKind::Release {
        return None;
    }
    let is_press = key.kind == KeyKind::Press;
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    if key.mods == ctrl && key.code == KeyCode::Char('c') {
        return is_press.then_some(HooksInput::Key(HooksKey::Close));
    }
    let is_plain = key.mods == Mods::default();
    if is_plain && matches!(key.code, KeyCode::Enter | KeyCode::Esc) {
        let step = match key.code {
            KeyCode::Enter => HooksKey::Enter,
            _ => HooksKey::Escape,
        };
        return is_press.then_some(HooksInput::Key(step));
    }
    if state.takes_text() {
        return typed(key, ctrl).map(|input| match (input, state.phase()) {
            // In the choice of the event there is only one field.
            (HooksInput::Edit(Edit::Start), Phase::Events { .. }) => {
                HooksInput::Key(HooksKey::First)
            }
            (HooksInput::Edit(Edit::End), Phase::Events { .. }) => HooksInput::Key(HooksKey::Last),
            (input, _) => input,
        });
    }
    if let Some(action) = keymap.resolve_hooks(&key) {
        return is_press.then_some(HooksInput::Key(match action {
            HooksAction::Add => HooksKey::Add,
            HooksAction::Remove => HooksKey::Remove,
            HooksAction::Reload => HooksKey::Reload,
        }));
    }
    if matches!(state.phase(), Phase::Question(_)) {
        match (key.code, is_plain) {
            (KeyCode::Tab | KeyCode::Right, true) => return Some(HooksInput::Key(HooksKey::Next)),
            (KeyCode::Left, true) | (KeyCode::Tab, false) => {
                return Some(HooksInput::Key(HooksKey::Previous));
            }
            _ => {}
        }
    }
    if !is_plain {
        return None;
    }
    if let Some(sight) = sight(state, area) {
        let last = sight.total.saturating_sub(sight.room);
        let is_question = matches!(state.phase(), Phase::Question(_));
        let row = match key.code {
            KeyCode::Up | KeyCode::Char('k') => sight.top.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => sight.top + 1,
            KeyCode::PageUp => sight.top.saturating_sub(sight.room),
            KeyCode::PageDown => sight.top + sight.room,
            KeyCode::Home => 0,
            // A jump would leave out what is between.
            KeyCode::End if !is_question => last,
            _ => return None,
        };
        return Some(HooksInput::ScrollTo(row.min(last)));
    }
    Some(HooksInput::Key(match key.code {
        KeyCode::Up | KeyCode::Char('k') => HooksKey::Up,
        KeyCode::Down | KeyCode::Char('j') => HooksKey::Down,
        KeyCode::Home => HooksKey::First,
        KeyCode::End => HooksKey::Last,
        _ => return None,
    }))
}

fn typed(key: Key, ctrl: Mods) -> Option<HooksInput> {
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    if key.mods == ctrl && key.code == KeyCode::Char('u') {
        return Some(HooksInput::Edit(Edit::Clear));
    }
    if key.mods == shift && key.code == KeyCode::Tab {
        return Some(HooksInput::Key(HooksKey::Previous));
    }
    if key.mods != Mods::default() && key.mods != shift {
        return None;
    }
    Some(match key.code {
        KeyCode::Char(c) if !c.is_control() => HooksInput::Text(c.to_string()),
        KeyCode::Up => HooksInput::Key(HooksKey::Up),
        KeyCode::Down => HooksInput::Key(HooksKey::Down),
        KeyCode::Tab => HooksInput::Key(HooksKey::Next),
        KeyCode::Left => HooksInput::Edit(Edit::Left),
        KeyCode::Right => HooksInput::Edit(Edit::Right),
        KeyCode::Home => HooksInput::Edit(Edit::Start),
        KeyCode::End => HooksInput::Edit(Edit::End),
        KeyCode::Backspace => HooksInput::Edit(Edit::Backspace),
        KeyCode::Delete => HooksInput::Edit(Edit::Delete),
        _ => return None,
    })
}

/// The styles of the page, from the theme.
pub(crate) struct Styles<'a> {
    pub(crate) views: &'a ViewStyles,
}

impl Styles<'_> {
    pub(crate) fn of(&self, token: Token, modifier: Modifier) -> Style {
        self.views.style(token, Style::new().add_modifier(modifier))
    }

    pub(crate) fn muted(&self) -> Style {
        self.of(tokens::LIST_MUTED, Modifier::empty())
    }

    pub(crate) fn row(&self) -> Style {
        self.of(tokens::LIST_ROW, Modifier::empty())
    }

    pub(crate) fn title(&self) -> Style {
        self.of(tokens::LIST_HEADER, Modifier::BOLD)
    }

    pub(crate) fn warning(&self) -> Style {
        self.of(tokens::LIST_WARNING, Modifier::BOLD)
    }

    pub(crate) fn selected(&self) -> Style {
        self.of(tokens::LIST_SELECTED, Modifier::REVERSED)
    }
}

pub(crate) type Rows = Vec<Line<'static>>;

/// What a phase shows.
#[derive(Default)]
struct Page {
    rows: Rows,
    /// The rows with the selected thing.
    selected: Option<(usize, usize)>,
    cursor: Option<(u16, usize)>,
    footer: String,
}

/// Draw the page. Returns where the cursor of a text field is.
pub fn render(
    state: &HooksState,
    area: Rect,
    buf: &mut Buffer,
    views: &ViewStyles,
    keymap: &KeyMap,
) -> Option<(u16, u16)> {
    if area.is_empty() {
        return None;
    }
    Clear.render(area, buf);
    let styles = Styles { views };
    // The last row belongs to the voice row, the one before it to the keys.
    let room = usize::from(area.height).saturating_sub(2);
    let page = match state.phase() {
        Phase::Loading => waiting(
            state,
            "Asking Hermes for its shell hooks…",
            area.width,
            &styles,
        ),
        Phase::Sending => waiting(
            state,
            "Sent to Hermes. Waiting for its answer…",
            area.width,
            &styles,
        ),
        Phase::Failed(said) => {
            let mut page = waiting(state, "", area.width, &styles);
            page.rows.extend(prose(said, area.width, styles.warning()));
            page.footer = hint(&[
                (&keymap.hooks_labels(HooksAction::Reload), "try again"),
                ("Esc", "close"),
            ]);
            page
        }
        Phase::List => list(state, area.width, room, &styles, keymap),
        Phase::Detail { .. } | Phase::Question(_) => long_page(state, area, &styles, keymap)
            .unwrap_or_else(|| Page {
                rows: prose(
                    "Make the terminal larger to read this.",
                    area.width,
                    styles.warning(),
                ),
                footer: hint(&[("Esc", "back"), ("Ctrl+C", "close")]),
                ..Page::default()
            }),
        Phase::Events { filter, selected } => {
            events(state, filter, *selected, area.width, room, &styles)
        }
        Phase::Form => state
            .draft()
            .map(|draft| form(draft, area.width, room, &styles))
            .unwrap_or_default(),
    };
    for ((index, line), y) in page.rows.iter().enumerate().take(room).zip(area.top()..) {
        buf.set_line(area.x, y, line, area.width);
        if page
            .selected
            .is_some_and(|(from, to)| (from..to).contains(&index))
        {
            let row = Rect::new(area.x, y, area.width, 1);
            chrome::selected_row(buf, row, views, tokens::LIST_SELECTED);
        }
    }
    if area.height >= 2 {
        let hints = chrome::hints(views, &page.footer, tokens::LIST_MUTED, styles.muted());
        buf.set_line(area.x, area.bottom() - 2, &hints, area.width);
    }
    views.finish(area, buf, tokens::LIST_BACKGROUND, true);
    let (x, row) = page.cursor.filter(|(_, row)| *row < room)?;
    Some((
        area.x + x.min(area.width - 1),
        area.y + u16::try_from(row).ok()?,
    ))
}

/// The keys of the last row for a list. Where they don't fit, the ones go that a person finds
/// without them: how to move, and how to read again.
fn list_hint(keys: [(&str, &str); 6], width: u16) -> String {
    let all = hint(&keys);
    if columns(&all) <= usize::from(width) {
        return all;
    }
    let [_, details, add, remove, _, close] = keys;
    hint(&[details, add, remove, close])
}

/// The keys of the last row. One without a chord is left out.
pub(crate) fn hint(keys: &[(&str, &str)]) -> String {
    let bound = keys.iter().filter(|(key, _)| !key.is_empty());
    let hints: Vec<String> = bound.map(|(key, does)| format!("{key} {does}")).collect();
    hints.join(" · ")
}

pub(crate) fn prose(text: &str, width: u16, style: Style) -> Rows {
    word_wrapped(text, width.min(PROSE))
        .into_iter()
        .map(|row| Line::styled(row, style))
        .collect()
}

pub(crate) fn columns(text: &str) -> usize {
    text.graphemes(true)
        .map(|grapheme| usize::from(grapheme_width(grapheme)))
        .sum()
}

/// Cut a text at the edge, so that every character of it can be counted.
pub(crate) fn pieces(text: &str, width: u16) -> Vec<String> {
    let mut pieces = vec![String::new()];
    let mut used = 0;
    for grapheme in text.graphemes(true) {
        let wide = grapheme_width(grapheme);
        if used + wide > width && used > 0 {
            pieces.push(String::new());
            used = 0;
        }
        if let Some(piece) = pieces.last_mut() {
            piece.push_str(grapheme);
        }
        used += wide;
    }
    pieces
}

fn exact(text: &str, width: u16, style: Style) -> Rows {
    pieces(text, width.saturating_sub(4))
        .into_iter()
        .map(|piece| Line::from(vec![Span::raw(INDENT), Span::styled(piece, style)]))
        .collect()
}

fn heading(state: &HooksState) -> String {
    format!("Shell hooks · profile {}", visible(state.profile()).text)
}

fn waiting(state: &HooksState, said: &str, width: u16, styles: &Styles<'_>) -> Page {
    let mut rows = prose(&heading(state), width, styles.title());
    for note in state.notes() {
        rows.extend(prose(note, width, styles.warning()));
    }
    if !said.is_empty() {
        rows.extend(prose(said, width, styles.muted()));
    }
    Page {
        rows,
        footer: hint(&[("Esc", "close")]),
        ..Page::default()
    }
}

pub(crate) fn part_rows(parts: &[Part], width: u16, styles: &Styles<'_>) -> Rows {
    let mut rows = Vec::new();
    for part in parts {
        match part {
            Part::Title(text) => rows.extend(prose(text, width, styles.title())),
            Part::Text(text) => rows.extend(prose(text, width, styles.row())),
            Part::Muted(text) => rows.extend(prose(text, width, styles.muted())),
            Part::Warning(text) => rows.extend(prose(text, width, styles.warning())),
            Part::Item(text) => {
                let inner = width.saturating_sub(2);
                for (index, mut row) in prose(text, inner, styles.row()).into_iter().enumerate() {
                    let mark = if index == 0 { "- " } else { INDENT };
                    row.spans.insert(0, Span::raw(mark));
                    rows.push(row);
                }
            }
            Part::Exact(text) => rows.extend(exact(text, width, styles.row())),
            Part::Gap => rows.push(Line::default()),
        }
    }
    rows
}

/// The answers of a question: beside each other, or below each other where there is no room.
fn choice_rows(question: &Question, width: u16) -> Vec<Vec<Choice>> {
    let choices = question.choices();
    let needs: usize = choices.iter().map(|choice| columns(&button(*choice))).sum();
    if needs + 2 * (choices.len() - 1) <= usize::from(width) {
        vec![choices.to_vec()]
    } else {
        choices.iter().map(|choice| vec![*choice]).collect()
    }
}

fn button(choice: Choice) -> String {
    format!("[ {} ]", choice.label())
}

fn long_page(state: &HooksState, area: Rect, styles: &Styles<'_>, keymap: &KeyMap) -> Option<Page> {
    let Sight { top, room, total } = sight(state, area)?;
    let mut rows: Rows = part_rows(&state.parts(), area.width, styles)
        .into_iter()
        .skip(top)
        .take(room)
        .collect();
    rows.resize(room, Line::default());
    let place = if total > room {
        let last = (top + room).min(total);
        let more = match (top > 0, last < total) {
            (_, true) => " · PgDn shows more",
            _ => " · PgUp goes back",
        };
        format!("Rows {} to {last} of {total}{more}", top + 1)
    } else {
        String::new()
    };
    let Phase::Question(question) = state.phase() else {
        rows.push(Line::styled(place, styles.muted()));
        let remove = keymap.hooks_labels(HooksAction::Remove);
        let footer = hint(&[("↑↓", "scroll"), (&remove, "remove"), ("Esc", "back")]);
        return Some(Page {
            rows,
            footer,
            ..Page::default()
        });
    };
    rows.push(match question.held() {
        Some(held) => Line::styled(held.text(), styles.warning()),
        None => Line::styled(place, styles.muted()),
    });
    let chosen = question.chosen();
    for choices in choice_rows(question, area.width) {
        let mut row = Line::default();
        for (index, choice) in choices.into_iter().enumerate() {
            if index > 0 {
                row.push_span(Span::raw("  "));
            }
            let style = if choice == chosen {
                styles.of(
                    tokens::DIALOG_BUTTON_FOCUSED,
                    Modifier::REVERSED | Modifier::BOLD,
                )
            } else {
                styles.of(tokens::DIALOG_BUTTON, Modifier::empty())
            };
            row.push_span(Span::styled(button(choice), style));
        }
        rows.push(row);
    }
    rows.push(Line::default());
    let footer = hint(&[
        ("←→", "choose"),
        ("Enter", "confirm"),
        ("↑↓", "scroll"),
        ("Esc", "back"),
    ]);
    Some(Page {
        rows,
        footer,
        ..Page::default()
    })
}

/// The first of `count` rows to show so that `selected` is one of the `fit` rows.
fn first(selected: usize, fit: usize, count: usize) -> usize {
    (selected + 1).saturating_sub(fit).min(count)
}

fn list(state: &HooksState, width: u16, room: usize, styles: &Styles<'_>, keymap: &KeyMap) -> Page {
    let hooks = &state.list().hooks;
    let mut rows = prose(&heading(state), width, styles.title());
    match state.list().accepts_all {
        Some(true) => rows.extend(prose(
            "Hermes allows every hook by its settings (hooks_auto_accept). Each command here runs without a question.",
            width,
            styles.warning(),
        )),
        Some(false) => {}
        None => rows.extend(prose(
            "It could not be read whether Hermes allows every hook by its settings (hooks_auto_accept).",
            width,
            styles.warning(),
        )),
    }
    for note in state.notes() {
        rows.extend(prose(note, width, styles.warning()));
    }
    let mut below = vec![Line::default()];
    if hooks.iter().any(|hook| !hook.has_file) {
        below.extend(prose(NO_FILE_IN_LIST, width, styles.muted()));
    }
    below.extend(prose(HALF_A_MINUTE, width, styles.muted()));
    below.extend(prose(NOT_SHOWN, width, styles.muted()));

    let add = keymap.hooks_labels(HooksAction::Add);
    let remove = keymap.hooks_labels(HooksAction::Remove);
    let reload = keymap.hooks_labels(HooksAction::Reload);
    if hooks.is_empty() {
        rows.push(Line::default());
        rows.extend(prose(
            "This profile has no shell hooks. With one, Hermes runs a command of yours by itself, for example each time a tool has run.",
            width,
            styles.row(),
        ));
        rows.extend(below);
        let footer = hint(&[(&add, "add"), (&reload, "read again"), ("Esc", "close")]);
        return Page {
            rows,
            footer,
            ..Page::default()
        };
    }
    rows.push(Line::default());
    let is_wide = width >= WIDE;
    let sizes = Sizes::of(state, width);
    if is_wide {
        let head = sizes.row("Event", "Tools", "Command", "Limit", "State");
        rows.push(Line::styled(format!("  {head}"), styles.muted()));
    }
    let each = if is_wide { 1 } else { 3 };
    // The notes below give way to the hooks when there is little room.
    let free = room.saturating_sub(rows.len());
    if free.saturating_sub(below.len()) < each * hooks.len().min(2) {
        below.clear();
    }
    let free = free.saturating_sub(below.len());
    let fits = hooks.len() * each <= free;
    let shown = (free.saturating_sub(usize::from(!fits)) / each).max(1);
    let start = first(state.selected(), shown, hooks.len());
    let mut selected = None;
    for (index, hook) in hooks.iter().enumerate().skip(start).take(shown) {
        let is_selected = index == state.selected();
        let from = rows.len();
        let mark = if is_selected { "> " } else { "  " };
        let style = if is_selected {
            styles.selected()
        } else {
            styles.row()
        };
        let texts = hook_texts(state, hook, is_wide, &sizes);
        for (index, text) in texts.into_iter().enumerate() {
            let mark = if index == 0 { mark } else { "    " };
            let text = cut_to_width(&format!("{mark}{text}"), width);
            rows.push(Line::styled(text, style));
        }
        if is_selected {
            selected = Some((from, rows.len()));
        }
    }
    if !fits {
        let text = format!("  {} of {} hooks", hooks.len().min(shown), hooks.len());
        rows.push(Line::styled(text, styles.muted()));
    }
    rows.extend(below);
    let keys = [
        ("↑↓", "choose"),
        ("Enter", "details"),
        (&*add, "add"),
        (&*remove, "remove"),
        (&*reload, "read again"),
        ("Esc", "close"),
    ];
    let footer = list_hint(keys, width);
    Page {
        rows,
        selected,
        footer,
        ..Page::default()
    }
}

fn tools(hook: &Hook) -> String {
    match &hook.matcher {
        Some(matcher) => visible(matcher).text,
        None if takes_tools(&hook.event) => "every tool".to_owned(),
        None => "-".to_owned(),
    }
}

fn hook_texts(state: &HooksState, hook: &Hook, is_wide: bool, sizes: &Sizes) -> Vec<String> {
    let event = visible(&hook.event).text;
    let limit = format!("{} s", hook.timeout);
    let standing = state.standing(hook);
    if is_wide {
        return vec![sizes.row(&event, &tools(hook), hook.summary.text(), &limit, &standing)];
    }
    let tools = match tools(hook).as_str() {
        "-" => String::new(),
        tools => format!(" · {tools}"),
    };
    let first = format!("{event}{tools} · {}", seconds(hook.timeout));
    vec![first, hook.summary.text().to_owned(), standing]
}

/// The widths of the columns.
struct Sizes {
    event: usize,
    tools: usize,
    command: usize,
    state: usize,
}

const LIMIT: usize = 6;

impl Sizes {
    fn of(state: &HooksState, width: u16) -> Self {
        let widest = |text: &dyn Fn(&Hook) -> String, least: usize, most: usize| {
            let widths = state.list().hooks.iter().map(|hook| columns(&text(hook)));
            widths.max().unwrap_or(0).clamp(least, most)
        };
        let event = widest(&|hook| visible(&hook.event).text, 5, 26);
        let tools = widest(&tools, 5, 18);
        let standing = widest(&|hook| state.standing(hook), 5, 50);
        let taken = 2 + event + tools + LIMIT + standing + 4 * 2;
        Self {
            event,
            tools,
            command: usize::from(width).saturating_sub(taken).max(16),
            state: standing,
        }
    }

    fn row(&self, event: &str, tools: &str, command: &str, limit: &str, state: &str) -> String {
        let cell = |text: &str, size: usize| {
            let text = cut_to_width(text, u16::try_from(size).unwrap_or(u16::MAX));
            let gap = " ".repeat(size.saturating_sub(columns(&text)));
            format!("{text}{gap}")
        };
        [
            cell(event, self.event),
            cell(tools, self.tools),
            cell(command, self.command),
            cell(limit, LIMIT),
            cell(state, self.state),
        ]
        .join("  ")
        .trim_end()
        .to_owned()
    }
}

fn events(
    state: &HooksState,
    filter: &str,
    selected: usize,
    width: u16,
    room: usize,
    styles: &Styles<'_>,
) -> Page {
    let mut rows = prose("New shell hook: at which event?", width, styles.title());
    let filter = cut_to_width(&visible(filter).text, width.saturating_sub(12));
    let label = "Search: ";
    let cursor = u16::try_from(columns(label) + columns(&filter)).unwrap_or(u16::MAX);
    let cursor = Some((cursor, rows.len()));
    rows.push(Line::from(vec![
        Span::styled(label, styles.muted()),
        Span::styled(filter, styles.row()),
    ]));
    rows.push(Line::default());
    let offered = state.offered();
    if offered.is_empty() {
        rows.extend(prose(
            "No event has this in its name.",
            width,
            styles.muted(),
        ));
    }
    let free = room.saturating_sub(rows.len());
    let shown = if offered.len() <= free {
        free
    } else {
        free.saturating_sub(1).max(1)
    };
    let start = first(selected, shown, offered.len());
    let name_width = offered.iter().map(|name| columns(name)).max().unwrap_or(0);
    let mut marked = None;
    for (index, event) in offered.iter().enumerate().skip(start).take(shown) {
        let is_selected = index == selected;
        let mark = if is_selected { "> " } else { "  " };
        let name = visible(event).text;
        let gap = " ".repeat(name_width.saturating_sub(columns(&name)) + 2);
        let text = format!("{mark}{name}{gap}{}", event_text(event));
        let style = if is_selected {
            marked = Some((rows.len(), rows.len() + 1));
            styles.selected()
        } else {
            styles.row()
        };
        rows.push(Line::styled(cut_to_width(text.trim_end(), width), style));
    }
    if offered.len() > shown {
        let text = format!("  {} more", offered.len() - shown);
        rows.push(Line::styled(text, styles.muted()));
    }
    Page {
        rows,
        selected: marked,
        cursor,
        footer: hint(&[
            ("Type", "to search"),
            ("↑↓", "choose"),
            ("Enter", "next"),
            ("Esc", "back"),
        ]),
    }
}

fn form(draft: &Draft, width: u16, room: usize, styles: &Styles<'_>) -> Page {
    let mut rows = prose("New shell hook", width, styles.title());
    let event = match event_text(&draft.event) {
        "" => format!("Event: {}", visible(&draft.event).text),
        about => format!("Event: {} ({about})", visible(&draft.event).text),
    };
    rows.extend(prose(&event, width, styles.row()));
    let mut cursor = (0, 0);
    let mut last = 0;
    for slot in draft.slots() {
        let is_focused = *slot == draft.focus();
        rows.push(Line::default());
        let mark = if is_focused { "> " } else { INDENT };
        let style = if is_focused {
            styles.title()
        } else {
            styles.row()
        };
        rows.push(Line::styled(format!("{mark}{}", slot.label()), style));
        let (before, after) = draft.field(*slot).shown();
        let inner = width.saturating_sub(4).max(1);
        let from = rows.len();
        let field = styles.of(tokens::DIALOG_INPUT, Modifier::UNDERLINED);
        rows.extend(exact(&format!("{before}{after}"), width, field));
        if is_focused {
            let head = pieces(&before, inner);
            let used = head.last().map_or(0, |piece| columns(piece));
            cursor = if used >= usize::from(inner) {
                (2, from + head.len())
            } else {
                (2 + used, from + head.len() - 1)
            };
            if cursor.1 >= rows.len() {
                rows.push(Line::default());
            }
        }
        let inset = |text: &str, style: Style| {
            prose(text, width.saturating_sub(2), style)
                .into_iter()
                .map(|mut row| {
                    row.spans.insert(0, Span::raw(INDENT));
                    row
                })
        };
        match draft.problem() {
            Some((at, said)) if at == *slot => rows.extend(inset(said, styles.warning())),
            _ => rows.extend(inset(slot.hint(), styles.muted())),
        }
        if is_focused {
            last = rows.len();
        }
    }
    // The cursor stays in sight, with what is said about its field if there is room for both.
    let top = last.saturating_sub(room).min(cursor.1.saturating_sub(1));
    let top = top.max((cursor.1 + 1).saturating_sub(room));
    rows.drain(..top.min(rows.len()));
    Page {
        rows,
        selected: None,
        cursor: Some((u16::try_from(cursor.0).unwrap_or(u16::MAX), cursor.1 - top)),
        footer: hint(&[
            ("Enter", "next"),
            ("↑↓", "field"),
            ("Ctrl+U", "clear"),
            ("Esc", "back"),
        ]),
    }
}

#[cfg(test)]
mod tests;
