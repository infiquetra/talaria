//! Draw the slash palette. Issue #223.
//!
//! The layout is stateless: the window of rows is worked out from the rows and the selection
//! on every frame, and only the buffer area it is given is touched.
//!
//! The bare list, shown for a lone `/`, may take half the terminal and names each group in a
//! heading. Typed results mix groups, so they stay within a third of the terminal and every
//! row carries the tag of its source. Settings follow the commands with their whole key and a tag
//! at every width, because the same word can name a setting of Hermes and a command of Talaria.

use std::ops::Range;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use talaria_core::commands::{CommandSource, PaletteRow, PaletteState, RowKind};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::PaletteSection;
use crate::live::LiveSection;
use crate::markdown::sanitize_untrusted;
use crate::theme::surfaces::{ViewStyles, tokens as t};

/// Selectable rows a window of typed results may hold.
const MAX_SELECTABLE: usize = 8;
/// Selectable rows a window of the bare list may hold.
const BARE_SELECTABLE: usize = 16;
/// Lines a scrolled window of the bare list needs before its first one goes to a heading.
const CARRIED_MIN_LINES: usize = 3;
/// Widest the name column grows, in cells.
const NAME_CAP: usize = 28;
/// Below this width the tag is dropped.
const TAG_MIN_WIDTH: u16 = 80;
/// At or above this width the footer shows the key hints.
const HINT_MIN_WIDTH: u16 = 60;
/// Tag of a row that opens a setting in `/config`.
const SETTING_TAG: &str = "Hermes setting";
/// Below this width a setting has no room for its tag.
const SETTING_TAG_MIN_WIDTH: u16 = 40;
/// Tag of a row the connection refused.
const REFUSED_TAG: &str = "not available here";
/// Key hints at the left of the footer.
const KEY_HINT: &str =
    "\u{2191}\u{2193} choose \u{b7} Tab complete \u{b7} Enter run \u{b7} Esc close";
/// Key hints while a setting is selected.
const SETTING_HINT: &str =
    "\u{2191}\u{2193} choose \u{b7} Tab complete \u{b7} Enter open \u{b7} Esc close";
/// Key hints while the list offers folders for `/cd`.
const FOLDER_HINT: &str =
    "\u{2191}\u{2193} choose \u{b7} Tab complete \u{b7} Enter move \u{b7} Esc close";
/// Key hints while the person has chosen a folder. Enter puts it into the line first.
const CHOSEN_FOLDER_HINT: &str = "\u{2191}\u{2193} choose \u{b7} Enter put in \u{b7} Esc close";
/// Key hints while the list offers skills for a word inside a prompt.
const PROMPT_HINT: &str =
    "\u{2191}\u{2193} choose \u{b7} Tab put in \u{b7} Enter send \u{b7} Esc close";

/// The draw used by [`LiveSection::render`]. Issue #223.
pub fn render_palette(section: &PaletteSection, area: Rect, buf: &mut Buffer) {
    render_palette_inner(section, area, buf, section.views.as_ref());
}

/// Draw the palette using the resolved view styles.
pub fn render_palette_with_theme(
    section: &PaletteSection,
    area: Rect,
    buf: &mut Buffer,
    views: &ViewStyles,
) {
    render_palette_inner(section, area, buf, Some(views));
}

fn render_palette_inner(
    section: &PaletteSection,
    area: Rect,
    buf: &mut Buffer,
    views: Option<&ViewStyles>,
) {
    let state = section.state();
    let height = palette_height(state, section.terminal_rows());
    let lines = height.min(area.height);
    if lines == 0 || area.width == 0 {
        return;
    }
    for y in area.y..area.y.saturating_add(lines) {
        for x in area.x..area.x.saturating_add(area.width) {
            buf[(x, y)].reset();
        }
    }

    let bare = state.browsing();
    let list_lines = usize::from(lines) - 1;
    let limits = Limits {
        lines: list_lines,
        ..Limits::of(state, section.terminal_rows())
    };
    let window = window(&state.rows, state.selected, limits);
    let name_column = Columns::of(&state.rows[window.clone()], area.width);
    let style = |token, fallback| views.map_or(fallback, |v| v.inline(token, fallback));
    let carried = carried_heading(&state.rows, &window, bare);
    for (offset, index) in window.take(list_lines).enumerate() {
        let y = area.y + u16::try_from(offset).unwrap_or(0);
        if offset == 0
            && let Some(heading) = &carried
        {
            draw_row(buf, area, y, heading, name_column, views, bare);
            continue;
        }
        let row = &state.rows[index];
        if index == state.selected && row.kind.selectable() {
            let reverse = Style::new().add_modifier(Modifier::REVERSED);
            buf.set_style(
                Rect::new(area.x, y, area.width, 1),
                views.map_or(reverse, |v| v.inline_selection(t::LIST_SELECTED, reverse)),
            );
        }
        draw_row(buf, area, y, row, name_column, views, bare);
    }
    let footer_style = style(t::LIST_MUTED, Style::new().add_modifier(Modifier::DIM));
    draw_footer(buf, area, area.y + lines - 1, state, footer_style);
    if let Some(views) = views {
        views.finish(area, buf, t::LIST_ROW, false);
    }
}

impl LiveSection for PaletteSection {
    fn height(&self, _width: u16) -> u16 {
        palette_height(self.state(), self.terminal_rows())
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        render_palette(self, area, buf);
    }
}

/// Lines the palette wants: the window plus the footer, within half the terminal for the
/// bare list and a third of it for typed results.
fn palette_height(state: &PaletteState, terminal_rows: u16) -> u16 {
    if !state.open || state.rows.is_empty() {
        return 0;
    }
    let limits = Limits::of(state, terminal_rows);
    let list_lines = window(&state.rows, state.selected, limits).len();
    u16::try_from(list_lines + 1).unwrap_or(u16::MAX)
}

/// How much of the list one window may show.
#[derive(Clone, Copy)]
struct Limits {
    /// List rows above the footer, headings included.
    lines: usize,
    /// Rows that can be selected.
    selectable: usize,
}

impl Limits {
    /// The live region stays bounded: the list and its footer take at most half the terminal
    /// for the bare list and a third for typed results, and never fewer than three rows.
    fn of(state: &PaletteState, terminal_rows: u16) -> Self {
        let (share, selectable) = if state.browsing() {
            (terminal_rows / 2, BARE_SELECTABLE)
        } else {
            (terminal_rows / 3, MAX_SELECTABLE)
        };
        Self {
            lines: usize::from(share.max(3) - 1),
            selectable,
        }
    }
}

/// How many commands Page Down moves the selection by, so that the next window starts with
/// the command under the last one drawn now. On the last page it reaches the last command.
pub fn page_down(state: &PaletteState, terminal_rows: u16) -> usize {
    let limits = Limits::of(state, terminal_rows);
    let bare = state.browsing();
    let commands = commands(&state.rows);
    let Some(at) = commands.iter().position(|&row| row == state.selected) else {
        return 1;
    };
    let (_, last_drawn) = drawn_commands(&state.rows, state.selected, limits, bare);
    let Some(next) = commands.iter().position(|&row| row > last_drawn) else {
        return (commands.len() - 1 - at).max(1);
    };
    // The furthest command whose own window still starts with the next command or above it.
    let target = commands
        .iter()
        .enumerate()
        .skip(next)
        .take_while(|&(_, &row)| drawn_commands(&state.rows, row, limits, bare).0 <= commands[next])
        .last()
        .map_or(next, |(place, _)| place);
    target.saturating_sub(at).max(1)
}

/// How many commands Page Up moves the selection by, so that the next window ends with the
/// command above the first one drawn now. On the first page it reaches the first command.
pub fn page_up(state: &PaletteState, terminal_rows: u16) -> usize {
    let limits = Limits::of(state, terminal_rows);
    let commands = commands(&state.rows);
    let Some(at) = commands.iter().position(|&row| row == state.selected) else {
        return 1;
    };
    let (first_drawn, _) = drawn_commands(&state.rows, state.selected, limits, state.browsing());
    let above = commands
        .iter()
        .rposition(|&row| row < first_drawn)
        .unwrap_or(0);
    at.saturating_sub(above).max(1)
}

/// The rows that can be selected, by their place in the list.
fn commands(rows: &[PaletteRow]) -> Vec<usize> {
    rows.iter()
        .enumerate()
        .filter_map(|(index, row)| row.kind.selectable().then_some(index))
        .collect()
}

/// The first and the last command a window with this selection draws, as places in `rows`.
/// Both are the selection when the window draws no other command.
fn drawn_commands(
    rows: &[PaletteRow],
    selected: usize,
    limits: Limits,
    bare: bool,
) -> (usize, usize) {
    let window = window(rows, selected, limits);
    // A carried heading is drawn where the window's first row would be.
    let hidden = usize::from(carried_heading(rows, &window, bare).is_some());
    let mut drawn = window
        .skip(hidden)
        .filter(|&index| rows[index].kind.selectable());
    let first = drawn.next().unwrap_or(selected);
    (first, drawn.next_back().unwrap_or(first))
}

/// The run of rows to draw, within `limits`. It starts at the first row, unless the selection
/// lies beyond it; then it ends at the selection and reaches back as far as the limits allow.
fn window(rows: &[PaletteRow], selected: usize, limits: Limits) -> Range<usize> {
    let max_lines = limits.lines;
    let mut selectable = 0;
    let mut end = 0;
    for row in rows.iter().take(max_lines) {
        if row.kind.selectable() {
            if selectable == limits.selectable {
                break;
            }
            selectable += 1;
        }
        end += 1;
    }
    if selected < end || selected >= rows.len() {
        return 0..end;
    }

    let mut start = selected + 1;
    selectable = usize::from(rows[selected].kind.selectable());
    while start > 0 && selected + 1 - start < max_lines {
        let counts = rows[start - 1].kind.selectable();
        if counts && selectable == limits.selectable {
            break;
        }
        selectable += usize::from(counts);
        start -= 1;
    }
    start..selected + 1
}

/// The heading a scrolled window of the bare list opens with, in place of its first row.
///
/// Rows of the bare list carry no source tag, so a window that starts inside a group would
/// not say which group its rows belong to. `None` for typed results, when the window already
/// opens with a heading, when the first row is the only one of its group in view, and when
/// the window has fewer than three lines: two commands are worth more there than a heading
/// and one.
fn carried_heading(rows: &[PaletteRow], window: &Range<usize>, bare: bool) -> Option<PaletteRow> {
    let first = rows.get(window.start)?;
    let second = rows.get(window.start + 1)?;
    if !bare
        || window.len() < CARRIED_MIN_LINES
        || first.kind != RowKind::Command
        || second.kind != RowKind::Command
    {
        return None;
    }
    Some(PaletteRow {
        kind: RowKind::Header,
        name: first.group.clone()?,
        description: String::new(),
        source: None,
        refused: false,
        takes_argument: false,
        group: None,
    })
}

/// The widths of the names in view.
#[derive(Clone, Copy)]
struct Columns {
    /// Commands take at most two fifths of the pane.
    commands: usize,
    /// The key of a setting is what tells it from the next one, so it is cut only where the pane
    /// ends or its tag starts.
    settings: usize,
}

impl Columns {
    fn of(rows: &[PaletteRow], width: u16) -> Self {
        let longest = |kind| {
            rows.iter()
                .filter(|row| row.kind == kind)
                .map(|row| cell_width(&clean(&row.name)))
                .max()
                .unwrap_or(0)
        };
        let tag = if width < SETTING_TAG_MIN_WIDTH {
            0
        } else {
            cell_width(SETTING_TAG) + 3
        };
        Self {
            commands: longest(RowKind::Command)
                .min(NAME_CAP)
                .min(usize::from(width) * 2 / 5),
            settings: longest(RowKind::Setting).min(usize::from(width).saturating_sub(2 + tag)),
        }
    }

    fn name(self, row: &PaletteRow) -> usize {
        if row.kind == RowKind::Setting {
            self.settings
        } else {
            self.commands
        }
    }
}

fn draw_row(
    buf: &mut Buffer,
    area: Rect,
    y: u16,
    row: &PaletteRow,
    name_column: Columns,
    views: Option<&ViewStyles>,
    bare: bool,
) {
    let style = |token, fallback| views.map_or(fallback, |v| v.inline(token, fallback));
    let width = usize::from(area.width);
    let text_width = width.saturating_sub(2);
    let x = area.x.saturating_add(2);
    match row.kind {
        RowKind::Header => {
            let style = style(
                t::LIST_HEADER,
                Style::new().add_modifier(Modifier::BOLD | Modifier::DIM),
            );
            let text = fit(&clean(&row.name), text_width);
            buf.set_stringn(x, y, &text, text_width, style);
        }
        RowKind::Hint | RowKind::Status => {
            let style = style(t::LIST_MUTED, Style::new().add_modifier(Modifier::DIM));
            let text = fit(&clean(&row.name), text_width);
            buf.set_stringn(x, y, &text, text_width, style);
        }
        RowKind::Folder => {
            // The end of a path tells it from the next one, so a long one loses its front.
            let text = fit_end(&clean(&row.name), text_width);
            buf.set_stringn(
                x,
                y,
                &text,
                text_width,
                Style::new().add_modifier(Modifier::BOLD),
            );
        }
        RowKind::Command | RowKind::Setting => {
            draw_command(buf, area, y, row, name_column.name(row), views, bare);
        }
    }
}

fn draw_command(
    buf: &mut Buffer,
    area: Rect,
    y: u16,
    row: &PaletteRow,
    name_column: usize,
    views: Option<&ViewStyles>,
    bare: bool,
) {
    let width = usize::from(area.width);
    let name = fit(&clean(&row.name), name_column);
    buf.set_stringn(
        area.x + 2,
        y,
        &name,
        name_column,
        Style::new().add_modifier(Modifier::BOLD),
    );

    let min_width = if row.kind == RowKind::Setting {
        SETTING_TAG_MIN_WIDTH
    } else {
        TAG_MIN_WIDTH
    };
    let tag = if area.width >= min_width {
        tag_for(row, views, bare)
    } else {
        None
    };
    let tag_start = tag.map(|(text, _)| width.saturating_sub(1 + cell_width(text)));
    let description_start = 2 + name_column + 2;
    let end = tag_start.map_or(width, |start| start.saturating_sub(2));
    let room = end.saturating_sub(description_start);
    let description = clean(&row.description);
    if room >= 8 || (!description.is_empty() && description.width() <= room) {
        let text = fit(&description, room);
        let x = area.x + u16::try_from(description_start).unwrap_or(0);
        buf.set_stringn(x, y, &text, room, Style::new());
    }
    if row.refused {
        let fallback = Style::new().add_modifier(Modifier::DIM);
        let style = views.map_or(fallback, |v| v.inline(t::LIST_DISABLED, fallback));
        buf.set_style(Rect::new(area.x, y, area.width, 1), style);
    }
    if let (Some((text, style)), Some(start)) = (tag, tag_start) {
        let x = area.x + u16::try_from(start).unwrap_or(0);
        let mut style = style;
        let themed = views.is_some_and(ViewStyles::active);
        if themed && buf[(x, y)].modifier.contains(Modifier::REVERSED) {
            // On a reversed row the colour of the text would be a fill of its own.
            (style.fg, style.bg) = (None, None);
        }
        buf.set_stringn(x, y, text, width - start, style);
    }
}

/// The tag text and style of a command row. An argument item has no source and no tag. In the
/// bare list the group heading names the source, so only a refused row is tagged.
fn tag_for<'a>(
    row: &'a PaletteRow,
    views: Option<&ViewStyles>,
    bare: bool,
) -> Option<(&'a str, Style)> {
    let dim = Style::new().add_modifier(Modifier::DIM);
    let style = |token| views.map_or(dim, |v| v.inline(token, dim));
    if row.refused {
        return Some((REFUSED_TAG, style(t::BADGE_DISABLED)));
    }
    if row.kind == RowKind::Setting {
        return Some((SETTING_TAG, style(t::LIST_MUTED)));
    }
    if bare {
        return None;
    }
    match row.source.as_ref()? {
        CommandSource::Talaria => Some((
            "talaria",
            views.map_or_else(crate::theme::legacy::palette_origin, |v| {
                v.inline(t::PALETTE_ORIGIN, crate::theme::legacy::palette_origin())
            }),
        )),
        other => Some((other.tag(), style(t::LIST_MUTED))),
    }
}

fn draw_footer(buf: &mut Buffer, area: Rect, y: u16, state: &PaletteState, dim: Style) {
    let width = usize::from(area.width);
    if let Some(text) = &state.footer {
        buf.set_stringn(area.x, y, fit(&clean(text), width), width, dim);
        return;
    }
    let shown = state
        .rows
        .iter()
        .filter(|row| matches!(row.kind, RowKind::Command | RowKind::Folder))
        .count();
    if area.width < HINT_MIN_WIDTH {
        let count = format!("{shown}/{}", state.total);
        let hint = "Esc close";
        let text = if count.width() + hint.width() + 3 <= width {
            format!("{hint} · {count}")
        } else {
            fit(hint, width)
        };
        buf.set_stringn(area.x, y, text, width, dim);
        return;
    }
    let hint = match state.selected_row() {
        _ if state.in_prompt() => PROMPT_HINT,
        Some(row) if row.kind == RowKind::Setting => SETTING_HINT,
        Some(row) if row.kind == RowKind::Folder => CHOSEN_FOLDER_HINT,
        None if state.rows.iter().any(|row| row.kind == RowKind::Folder) => FOLDER_HINT,
        _ => KEY_HINT,
    };
    let mut count = format!("{shown} of {}", state.total);
    let settings = state.rows.iter().filter(|row| row.kind == RowKind::Setting);
    let settings = match settings.count() {
        0 => String::new(),
        1 => " \u{b7} 1 setting".to_owned(),
        found => format!(" \u{b7} {found} settings"),
    };
    if cell_width(hint) + 1 + cell_width(&count) + cell_width(&settings) <= width {
        count.push_str(&settings);
    }
    let start = width.saturating_sub(cell_width(&count));
    buf.set_stringn(area.x, y, fit(hint, start.saturating_sub(1)), width, dim);
    let x = area.x + u16::try_from(start).unwrap_or(0);
    buf.set_stringn(x, y, &count, width - start, dim);
}

/// Hermes text made safe to lay out: control and bidirectional characters become visible
/// stand-ins, and the line breaks and tabs left over become spaces.
pub(super) fn clean(text: &str) -> String {
    sanitize_untrusted(text)
        .chars()
        .map(|ch| if ch == '\n' || ch == '\t' { ' ' } else { ch })
        .collect()
}

fn cell_width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// `text` cut at its front with `…` so that it takes at most `max` cells.
fn fit_end(text: &str, max: usize) -> String {
    if cell_width(text) <= max {
        return text.to_owned();
    }
    let start = text
        .char_indices()
        .map(|(at, ch)| at + ch.len_utf8())
        .find(|&at| cell_width(&text[at..]) < max);
    match start {
        Some(at) if max > 0 => format!("\u{2026}{}", &text[at..]),
        _ => String::new(),
    }
}

/// `text` cut with `…` so that it takes at most `max` cells.
fn fit(text: &str, max: usize) -> String {
    if cell_width(text) <= max {
        return text.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let step = UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + step > max - 1 {
            break;
        }
        used += step;
        out.push(ch);
    }
    out.push('\u{2026}');
    out
}
