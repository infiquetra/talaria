//! The page of the group chats: the list of all rooms, one open room, and its details.

mod sheet;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Widget};
use talaria_core::local_zone::{LocalZone, day_text};
use talaria_core::rooms::{
    KeyNames, OpenRoom, RoomsInput, RoomsKey, RoomsState, Row, Said, Tone, Top,
};
use unicode_segmentation::UnicodeSegmentation;

pub use sheet::Sheet;

use crate::checklist::cut_to_width;
use crate::chrome;
use crate::history::{grapheme_width, word_wrapped};
use crate::keys::{Action, Key, KeyCode, KeyKind, KeyMap, Mods, RoomsAction};
use crate::theme::surfaces::{Token, ViewStyles, tokens};

/// Prose is not longer than this in a row.
const PROSE: u16 = 100;
/// From this width on, a room has one line in the list.
const WIDE: u16 = 100;
/// The rows below the messages: one for a word about the place, one for the keys, and the last
/// one, which belongs to the voice row.
const BELOW: usize = 3;
/// So many rows of messages stay, however much there is to say above them.
const FEWEST: usize = 4;

const NO_ROOMS: &str = "There are no group chats yet: in a group chat you talk with several profiles of Hermes at once, and Hermes Desktop makes one.";
const NO_LINK: &str =
    "No connection to Hermes. What is new and what goes on now is shown when it is back.";
const REMADE: &str = "Hermes has made this room anew. Its earlier messages are gone.";

/// The styles of the page, from the theme.
struct Styles<'a> {
    views: &'a ViewStyles,
}

impl Styles<'_> {
    fn of(&self, token: Token, modifier: Modifier) -> Style {
        self.views.style(token, Style::new().add_modifier(modifier))
    }

    fn muted(&self) -> Style {
        self.of(tokens::LIST_MUTED, Modifier::empty())
    }

    fn row(&self) -> Style {
        self.of(tokens::LIST_ROW, Modifier::empty())
    }

    fn title(&self) -> Style {
        self.of(tokens::LIST_HEADER, Modifier::BOLD)
    }

    fn warning(&self) -> Style {
        self.of(tokens::LIST_WARNING, Modifier::BOLD)
    }

    fn tone(&self, tone: Tone) -> Style {
        match tone {
            Tone::Plain | Tone::Exact => self.row(),
            Tone::Muted => self.muted(),
            Tone::Warning => self.warning(),
        }
    }
}

type Rows = Vec<Line<'static>>;

fn prose(text: &str, width: u16, style: Style) -> Rows {
    word_wrapped(text, width.min(PROSE))
        .into_iter()
        .map(|row| Line::styled(row, style))
        .collect()
}

fn columns(text: &str) -> usize {
    text.graphemes(true)
        .map(|grapheme| usize::from(grapheme_width(grapheme)))
        .sum()
}

/// Cut a text at the edge, so that every character of it is there.
fn exact(text: &str, width: u16, style: Style) -> Rows {
    let width = width.saturating_sub(4).max(1);
    let mut rows = vec![String::new()];
    let mut used = 0;
    for grapheme in text.graphemes(true) {
        let wide = grapheme_width(grapheme);
        if used + wide > width && used > 0 {
            rows.push(String::new());
            used = 0;
        }
        if let Some(row) = rows.last_mut() {
            row.push_str(grapheme);
        }
        used += wide;
    }
    let row = |text| Line::from(vec![Span::raw("  "), Span::styled(text, style)]);
    rows.into_iter().map(row).collect()
}

/// The keys of the last row. One without a chord is left out, and where they don't fit, the last
/// ones before the way back.
fn hint(keys: &[(&str, &str)], width: u16) -> String {
    let mut hints: Vec<String> = keys
        .iter()
        .filter(|(key, _)| !key.is_empty())
        .map(|(key, does)| format!("{key} {does}"))
        .collect();
    while hints.len() > 1 && columns(&hints.join(" · ")) > usize::from(width) {
        hints.remove(hints.len() - 2);
    }
    hints.join(" · ")
}

fn first_label(labels: &str) -> String {
    labels.split(", ").next().unwrap_or_default().to_owned()
}

fn key_names(keymap: &KeyMap) -> KeyNames {
    KeyNames {
        attention: keymap.label(Action::AttentionNext).unwrap_or_default(),
        details: first_label(&keymap.rooms_labels(RoomsAction::Details)),
        reload: first_label(&keymap.rooms_labels(RoomsAction::Reload)),
    }
}

/// A day and a time, with the year for one of another year.
fn moment(zone: &LocalZone, at_ms: i64, newest_ms: i64) -> String {
    let day = |at: i64| day_text(zone.day(at));
    let text = day(at_ms);
    let year = |text: &str| text.rsplit(' ').next().unwrap_or_default().to_owned();
    // `Tue 29 Dec 2026` without the weekday, and without the year where it is the same.
    let mut parts = text.split(' ').skip(1);
    let (date, month) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    if year(&text) == year(&day(newest_ms)) {
        format!("{date} {month} {}", zone.clock(at_ms))
    } else {
        format!("{date} {month} {}", year(&text))
    }
}

/// What a phase shows.
#[derive(Default)]
struct Page {
    rows: Rows,
    /// The rows with the selected room.
    selected: Option<(usize, usize)>,
    /// What stands in the row above the keys.
    note: Option<Line<'static>>,
    footer: String,
}

/// Draw the page.
pub fn render(
    state: &RoomsState,
    area: Rect,
    buf: &mut Buffer,
    views: &ViewStyles,
    keymap: &KeyMap,
    sheet: &mut Sheet,
) {
    if area.is_empty() {
        return;
    }
    Clear.render(area, buf);
    let styles = Styles { views };
    let height = usize::from(area.height);
    let room = height.saturating_sub(BELOW).max(1);
    sheet.shown.clear();
    let mut page = match (state.room(), state.details()) {
        (Some(open), Some(top)) => {
            details(state, open, top, area.width, room, &styles, keymap, sheet)
        }
        (Some(open), None) => messages(state, open, area.width, room, &styles, keymap, sheet),
        (None, _) => list(state, area.width, room, &styles, keymap, sheet),
    };
    if let Some(note) = state.note() {
        page.note = Some(Line::styled(note.to_owned(), styles.warning()));
    }
    page.rows.truncate(room);
    for ((index, line), y) in page.rows.iter().enumerate().zip(area.top()..area.bottom()) {
        buf.set_line(area.x, y, line, area.width);
        if page
            .selected
            .is_some_and(|(from, to)| (from..to).contains(&index))
        {
            let row = Rect::new(area.x, y, area.width, 1);
            chrome::selected_row(buf, row, views, tokens::LIST_SELECTED);
        }
    }
    if height >= BELOW
        && let Some(note) = page.note
    {
        buf.set_line(area.x, area.bottom() - 3, &note, area.width);
    }
    if height >= 2 {
        let hints = chrome::hints(views, &page.footer, tokens::LIST_MUTED, styles.muted());
        buf.set_line(area.x, area.bottom() - 2, &hints, area.width);
    }
    views.finish(area, buf, tokens::LIST_BACKGROUND, true);
}

/// What the page needs from Hermes for what is on the screen now. Each wish is told once.
#[must_use]
pub fn wish(state: &RoomsState, sheet: &mut Sheet) -> Option<RoomsInput> {
    match state.room() {
        Some(open) => {
            let wants = sheet.wants_older(open, state.is_connected());
            wants.then_some(RoomsInput::Fill)
        }
        None => sheet.new_rows().map(RoomsInput::Shown),
    }
}

/// What a key does here.
#[must_use]
pub fn handle_key(
    state: &RoomsState,
    key: Key,
    keymap: &KeyMap,
    sheet: &mut Sheet,
) -> Option<RoomsInput> {
    if key.kind == KeyKind::Release {
        return None;
    }
    let is_press = key.kind == KeyKind::Press;
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    let once = |does| is_press.then_some(RoomsInput::Key(does));
    if key.mods == ctrl && key.code == KeyCode::Char('c') {
        return once(RoomsKey::Close);
    }
    if let Some(action) = keymap.resolve_rooms(&key) {
        return once(match action {
            RoomsAction::Reload => RoomsKey::Reload,
            RoomsAction::Details => RoomsKey::Details,
        });
    }
    if key.mods != Mods::default() {
        return None;
    }
    let is_reading = state.room().is_some() && state.details().is_none();
    let step = match key.code {
        KeyCode::Enter => return once(RoomsKey::Enter),
        KeyCode::Esc => return once(RoomsKey::Back),
        KeyCode::Up => RoomsKey::Up,
        KeyCode::Down => RoomsKey::Down,
        // Among the messages a letter does nothing: it belongs to what a person writes there.
        KeyCode::Char('k') if !is_reading => RoomsKey::Up,
        KeyCode::Char('j') if !is_reading => RoomsKey::Down,
        KeyCode::PageUp => RoomsKey::PageUp,
        KeyCode::PageDown => RoomsKey::PageDown,
        KeyCode::Home => RoomsKey::First,
        KeyCode::End => RoomsKey::Last,
        _ => return None,
    };
    match (state.room(), state.details()) {
        (Some(open), None) => sheet.step(open, step),
        (Some(_), Some(_)) => Some(RoomsInput::DetailsFrom(sheet.details_step(step))),
        (None, _) => Some(RoomsInput::Key(step)),
    }
}

/// What has to be told before everything else: that nothing is read now, or why it failed.
fn trouble(state: &RoomsState, width: u16, styles: &Styles<'_>, reload: &str) -> Rows {
    if !state.is_connected() {
        return prose(NO_LINK, width, styles.warning());
    }
    let text = match state.room() {
        Some(open) => open.trouble().map(str::to_owned),
        None => state.index().trouble().map(|failure| failure.text()),
    };
    let Some(text) = text else {
        return Rows::new();
    };
    let again = match reload {
        "" => String::new(),
        key => format!(" {key} reads it again."),
    };
    prose(&format!("{text}{again}"), width, styles.warning())
}

fn title(open: &OpenRoom) -> String {
    let about = open.about();
    let names: Vec<&str> = about.members.iter().map(|member| &*member.name).collect();
    let profile = talaria_core::hooks::visible(&about.key.profile).text;
    let name = &about.name;
    format!("{name} · {} · profile {profile}", names.join(", "))
}

fn said(lines: &[Said], width: u16, styles: &Styles<'_>) -> Rows {
    let rows = lines.iter().flat_map(|line| match line.tone {
        Tone::Exact => exact(&line.text, width, styles.row()),
        tone => prose(&line.text, width, styles.tone(tone)),
    });
    rows.collect()
}

/// The room, what goes on in it, and the line above the messages.
fn head(
    state: &RoomsState,
    open: &OpenRoom,
    width: u16,
    most: usize,
    styles: &Styles<'_>,
    keymap: &KeyMap,
    zone: Option<&LocalZone>,
) -> Rows {
    let keys = key_names(keymap);
    let mut rows = vec![Line::styled(
        cut_to_width(&title(open), width),
        styles.title(),
    )];
    if let Some(gone) = open.gone() {
        let text = format!("{gone} Esc goes back to the list.");
        rows.extend(prose(&text, width, styles.warning()));
        return rows;
    }
    if open.was_remade() {
        rows.extend(prose(REMADE, width, styles.warning()));
    }
    rows.extend(trouble(state, width, styles, &keys.reload));
    match open.status() {
        Some(status) => {
            for line in status.lines(zone, &keys, state.is_remote(), false) {
                match line.tone {
                    // The details have it in full.
                    Tone::Exact => {
                        let text = cut_to_width(&line.text, width.saturating_sub(4));
                        rows.push(Line::from(vec![
                            Span::raw("  "),
                            Span::styled(text, styles.row()),
                        ]));
                    }
                    tone => rows.extend(prose(&line.text, width, styles.tone(tone))),
                }
            }
        }
        None if state.is_connected() && open.trouble().is_none() => {
            rows.extend(prose("Reading the room…", width, styles.muted()));
        }
        None => {}
    }
    if rows.len() > most {
        rows.truncate(most.saturating_sub(1).max(1));
        let text = match keys.details.as_str() {
            "" => "…".to_owned(),
            key => format!("… {key} shows the rest."),
        };
        rows.push(Line::styled(text, styles.muted()));
    }
    rows
}

/// The line between what goes on and the messages: the day of the first one on the screen, and
/// what is above it.
fn rule(
    open: &OpenRoom,
    day: Option<String>,
    is_top: bool,
    width: u16,
    styles: &Styles<'_>,
) -> Line<'static> {
    let above = match open.top() {
        _ if !is_top => None,
        Top::Start => Some("this is the start of the room".to_owned()),
        Top::More => Some("older messages are above".to_owned()),
        Top::Loading => Some("reading older messages…".to_owned()),
        Top::Failed(why) => Some(format!(
            "older messages could not be read. {why} ↑ tries again"
        )),
    };
    let texts: Vec<String> = day.into_iter().chain(above).collect();
    let text = match texts.join(" · ") {
        text if text.is_empty() => String::new(),
        text => format!("── {} ", cut_to_width(&text, width.saturating_sub(6))),
    };
    let rest = usize::from(width).saturating_sub(columns(&text));
    Line::styled(format!("{text}{}", "─".repeat(rest)), styles.muted())
}

fn messages(
    state: &RoomsState,
    open: &OpenRoom,
    width: u16,
    room: usize,
    styles: &Styles<'_>,
    keymap: &KeyMap,
    sheet: &mut Sheet,
) -> Page {
    let most = room.saturating_sub(1 + FEWEST).max(1);
    let zone = sheet.zone.clone();
    let mut rows = head(state, open, width, most, styles, keymap, zone.as_ref());
    let height = room.saturating_sub(rows.len() + 1).max(1);
    sheet.lay_out(open, width, height, styles.views);
    let first = sheet.first();
    let entry = open.log().entries().get(first.entry);
    let day = entry.and_then(|entry| Some(day_text(zone.as_ref()?.day(entry.at_ms))));
    let is_top = first.entry == 0 && first.row == 0;
    rows.push(rule(open, day, is_top, width, styles));
    if entry.is_none() {
        let text = match open.top() {
            Top::Start => "Nobody has written here yet.",
            _ => "",
        };
        rows.push(Line::styled(text, styles.muted()));
    }
    rows.extend(sheet.rows(open, height));

    let note = match open.new_below() {
        _ if open.gone().is_some() => None,
        0 if open.is_loading() && open.log().last() > open.log().base() => {
            Some(Line::styled("Reading newer messages…", styles.muted()))
        }
        0 => None,
        1 => Some(Line::styled(
            "1 new message below. End goes to it.",
            styles.warning(),
        )),
        count => {
            let text = format!("{count} new messages below. End goes to the last one.");
            Some(Line::styled(text, styles.warning()))
        }
    };
    let keys = key_names(keymap);
    let footer = hint(
        &[
            ("↑↓", "scroll"),
            ("End", "newest"),
            (&keys.details, "details"),
            (&keys.reload, "read again"),
            ("Esc", "back"),
        ],
        width,
    );
    Page {
        rows,
        note,
        footer,
        ..Page::default()
    }
}

#[expect(clippy::too_many_arguments, reason = "the page and where it is drawn")]
fn details(
    state: &RoomsState,
    open: &OpenRoom,
    top: usize,
    width: u16,
    room: usize,
    styles: &Styles<'_>,
    keymap: &KeyMap,
    sheet: &mut Sheet,
) -> Page {
    let about = open.about();
    let mut rows = prose(&about.name, width, styles.title());
    rows.push(Line::default());
    let keys = key_names(keymap);
    rows.extend(trouble(state, width, styles, &keys.reload));
    match (open.gone(), open.status()) {
        (Some(gone), _) => rows.extend(prose(gone, width, styles.warning())),
        (None, Some(status)) => {
            let lines = status.lines(sheet.zone.as_ref(), &keys, state.is_remote(), true);
            rows.extend(said(&lines, width, styles));
        }
        (None, None) => {}
    }
    rows.push(Line::default());
    let profile = talaria_core::hooks::visible(&about.key.profile).text;
    rows.extend(prose(&format!("Profile: {profile}"), width, styles.row()));
    let names: Vec<&str> = about.members.iter().map(|member| &*member.name).collect();
    let members = format!("Members: {}", names.join(", "));
    rows.extend(prose(&members, width, styles.row()));
    if let Some(zone) = &sheet.zone {
        let at = about.updated_ms;
        let text = format!(
            "Last change: {} at {}",
            day_text(zone.day(at)),
            zone.clock(at)
        );
        rows.extend(prose(&text, width, styles.row()));
    }
    let id = talaria_core::hooks::visible(&about.key.room_id).text;
    rows.extend(prose(&format!("Id: {id}"), width, styles.muted()));

    let total = rows.len();
    let top = top.min(total.saturating_sub(room));
    sheet.details = (top, room, total);
    let rows: Rows = rows.into_iter().skip(top).take(room).collect();
    let note = (total > room).then(|| {
        let last = (top + room).min(total);
        let text = format!("Rows {} to {last} of {total}", top + 1);
        Line::styled(text, styles.muted())
    });
    Page {
        rows,
        note,
        footer: hint(&[("↑↓", "scroll"), ("Esc", "back to the messages")], width),
        ..Page::default()
    }
}

fn list(
    state: &RoomsState,
    width: u16,
    room: usize,
    styles: &Styles<'_>,
    keymap: &KeyMap,
    sheet: &mut Sheet,
) -> Page {
    let index = state.index();
    let keys = key_names(keymap);
    let mut rows = prose("Group chats of all profiles", width, styles.title());
    rows.extend(trouble(state, width, styles, &keys.reload));
    if let Some(profile) = index.only() {
        let profile = talaria_core::hooks::visible(profile).text;
        let text = format!("Only the rooms of the profile {profile} can be read here.");
        rows.extend(prose(&text, width, styles.warning()));
    }
    if !index.unread().is_empty() {
        let names: Vec<String> = index
            .unread()
            .iter()
            .map(|name| talaria_core::hooks::visible(name).text)
            .collect();
        let text = format!("Rooms could not be read for: {}.", names.join(", "));
        rows.extend(prose(&text, width, styles.warning()));
    }
    let close = hint(&[(&keys.reload, "read again"), ("Esc", "close")], width);
    if index.rows().is_empty() {
        rows.push(Line::default());
        if index.is_read() {
            rows.extend(prose(NO_ROOMS, width, styles.row()));
        } else if state.is_connected() && index.trouble().is_none() {
            rows.extend(prose(
                "Asking Hermes for its group chats…",
                width,
                styles.muted(),
            ));
        }
        return Page {
            rows,
            footer: close,
            ..Page::default()
        };
    }
    rows.push(Line::default());
    let is_wide = width >= WIDE;
    let sizes = Sizes::of(index.rows(), width, sheet.zone.as_ref());
    if is_wide {
        let head = sizes.row(["Room", "Profile", "Members", "Changed", "Now"]);
        rows.push(Line::styled(format!("  {head}"), styles.muted()));
    }
    let each = if is_wide { 1 } else { 2 };
    let free = room.saturating_sub(rows.len());
    let count = index.rows().len();
    let fit = (free / each).max(1);
    let place = index.selected_place();
    let start = sheet.list_start(place, fit, count);
    let mut selected = None;
    for (at, row) in index.rows().iter().enumerate().skip(start).take(fit) {
        let from = rows.len();
        rows.extend(sizes.lines((at, row), at == place, width, styles));
        sheet.shown.push(row.about.key.clone());
        if at == place {
            selected = Some((from, rows.len()));
        }
    }
    let note = (count > fit).then(|| {
        let last = (start + fit).min(count);
        Line::styled(
            format!("Rooms {} to {last} of {count}", start + 1),
            styles.muted(),
        )
    });
    let footer = hint(
        &[
            ("↑↓", "choose"),
            ("Enter", "open"),
            (&keys.reload, "read again"),
            ("Esc", "close"),
        ],
        width,
    );
    Page {
        rows,
        selected,
        note,
        footer,
    }
}

/// The widths of the columns.
struct Sizes {
    sizes: [usize; 5],
    changed: Vec<String>,
}

impl Sizes {
    fn of(rows: &[Row], width: u16, zone: Option<&LocalZone>) -> Self {
        let newest = rows.first().map_or(0, |row| row.about.updated_ms);
        let changed = |row: &Row| {
            zone.map_or_else(String::new, |zone| {
                moment(zone, row.about.updated_ms, newest)
            })
        };
        let changed: Vec<String> = rows.iter().map(changed).collect();
        let widest = |texts: &mut dyn Iterator<Item = usize>, least: usize, most: usize| {
            texts.max().unwrap_or(0).clamp(least, most)
        };
        let when = widest(&mut changed.iter().map(|text| columns(text)), 7, 12);
        let profile = widest(
            &mut rows.iter().map(|row| columns(&row.about.key.profile)),
            7,
            16,
        );
        let marks = rows
            .iter()
            .filter_map(Row::mark)
            .map(|mark| columns(&mark.text));
        let mark = widest(&mut { marks }, 16, 34);
        let taken = 2 + profile + when + mark + 4 * 2;
        let rest = usize::from(width).saturating_sub(taken).max(20);
        let name = widest(
            &mut rows.iter().map(|row| columns(&row.about.name)),
            8,
            rest / 2,
        );
        Self {
            sizes: [name, profile, rest - name, when, mark],
            changed,
        }
    }

    fn row(&self, texts: [&str; 5]) -> String {
        let cells = texts.iter().zip(self.sizes).map(|(text, size)| {
            let text = cut_to_width(text, u16::try_from(size).unwrap_or(u16::MAX));
            let gap = " ".repeat(size.saturating_sub(columns(&text)));
            format!("{text}{gap}")
        });
        cells.collect::<Vec<_>>().join("  ").trim_end().to_owned()
    }

    fn lines(
        &self,
        (at, row): (usize, &Row),
        is_selected: bool,
        width: u16,
        styles: &Styles<'_>,
    ) -> Rows {
        let about = &row.about;
        let names: Vec<&str> = about.members.iter().map(|member| &*member.name).collect();
        let names = names.join(", ");
        let profile = talaria_core::hooks::visible(&about.key.profile).text;
        let now = row.mark().map_or("…", |mark| &mark.text);
        let tone = row.mark().map_or(Tone::Muted, |mark| mark.tone);
        let base = if is_selected {
            styles.of(tokens::LIST_SELECTED, Modifier::REVERSED)
        } else {
            styles.row()
        };
        let now_style = if is_selected { base } else { styles.tone(tone) };
        let mark = if is_selected { "> " } else { "  " };
        let changed = self.changed.get(at).cloned().unwrap_or_default();
        if width >= WIDE {
            let mut text = self.row([&about.name, &profile, &names, &changed, ""]);
            let start = self.sizes[..4].iter().sum::<usize>() + 4 * 2;
            text.push_str(&" ".repeat(start.saturating_sub(columns(&text))));
            let now = cut_to_width(now, u16::try_from(self.sizes[4]).unwrap_or(u16::MAX));
            return vec![Line::from(vec![
                Span::styled(format!("{mark}{text}"), base),
                Span::styled(now, now_style),
            ])];
        }
        let left = usize::from(width).saturating_sub(columns(&changed) + 1);
        let left = u16::try_from(left).unwrap_or(u16::MAX);
        let mut first = cut_to_width(&format!("{mark}{} · {profile}", about.name), left);
        let gap = usize::from(width).saturating_sub(columns(&first) + columns(&changed));
        first.push_str(&" ".repeat(gap));
        first.push_str(&changed);
        let now = cut_to_width(now, width.saturating_sub(4));
        let rest = usize::from(width).saturating_sub(4 + columns(&now));
        let names = cut_to_width(&format!(" · {names}"), u16::try_from(rest).unwrap_or(0));
        vec![
            Line::styled(first, base),
            Line::from(vec![
                Span::styled("    ", base),
                Span::styled(now, now_style),
                Span::styled(names, if is_selected { base } else { styles.muted() }),
            ]),
        ]
    }
}

#[cfg(test)]
mod tests;
