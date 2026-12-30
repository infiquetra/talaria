//! Session directory layout and rendering.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use talaria_core::directory::export::{ExportFormat, fallback_name};
use talaria_core::directory::foreign::ForeignSource;
use talaria_core::directory::rows::{
    DirectoryRow, RowKey, RowOrigin, format_age, short_model_text,
};
use talaria_core::directory::state::{
    ExportDialog, FolderScope, LineEditor, PickerMode, PickerState, ProfileFilter, ProfileLoad,
    WaitingFor,
};
use talaria_core::directory::words::Found;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::found;
use super::window::{Lines, Window};
use crate::chrome;
use crate::history::{grapheme_width, sanitize, word_wrapped};
use crate::put_away::{Foot, PutAwayKeys, hints};
use crate::theme::surfaces::{ViewStyles, tokens as t};

/// The narrowest overlay that draws the list.
const MIN_WIDTH: u16 = 24;
/// The shortest overlay that draws the list.
const MIN_HEIGHT: u16 = 6;
/// The width of the age column.
const AGE_WIDTH: usize = 10;
/// The width of the message count column.
const MESSAGE_WIDTH: usize = 9;
/// The widest the profile column grows.
const PROFILE_CAP: usize = 12;
/// The widest the model column grows.
const MODEL_CAP: usize = 20;
/// Below this width the profile column is left out.
const PROFILE_MIN_WIDTH: u16 = 40;
/// Below this width the model column is left out.
const MODEL_MIN_WIDTH: u16 = 92;
/// Below this width the message count column is left out.
const MESSAGE_MIN_WIDTH: u16 = 88;
/// The text an untitled row carries.
const UNTITLED: &str = "untitled session";
/// The text the overlay draws when it does not fit.
const TOO_SMALL: &str = " Window too small for the session list. Esc closes.";
/// The caret block the editor and the search line end with.
const CARET: &str = "\u{258f}";
/// The opening of the scope note, which is already a whole sentence.
const SCOPE_NOTE_PREFIX: &str = "Showing only the profile";
/// The opening of the side failure sentence.
const SIDE_FAILURE_PREFIX: &str = "Could not reach Hermes to list sessions";
const FOOTER: &str = "↑↓ move · Enter open · / search · Tab profile · Esc close";
const FOOTER_NARROW: &str = "Enter open · / search · Esc close";
/// The footer of the search line.
const FOOTER_SEARCH: &str = "type to filter \u{b7} Enter keep \u{b7} Esc clear";
/// The footer of the rename editor.
const FOOTER_RENAME: &str = "Enter rename \u{b7} Esc cancel";
/// The picker's styles.
#[derive(Clone, Debug)]
pub struct PickerTheme {
    /// The header line.
    pub header: Style,
    /// A group header.
    pub group: Style,
    /// The cursor and the foreground marker.
    pub marker: Style,
    /// Text that steps back: an untitled row, a source tag, a failed profile.
    pub dim: Style,
    /// The notice line and the empty state.
    pub notice: Style,
    /// The footer.
    pub footer: Style,
    /// The chosen format of the export dialog.
    pub chosen: Style,
    pub(super) row: Style,
    divider: Style,
    running: Style,
    finished: Style,
    /// A word of the search in a message.
    pub(super) found: Style,
}

impl PickerTheme {
    /// The default theme.
    pub fn new() -> Self {
        Self {
            header: Style::new().bold(),
            group: Style::new().bold(),
            marker: Style::new().bold(),
            dim: Style::new().add_modifier(Modifier::DIM),
            notice: Style::new(),
            footer: Style::new().add_modifier(Modifier::DIM),
            chosen: Style::new().add_modifier(Modifier::REVERSED),
            row: Style::new(),
            divider: Style::new().dim(),
            running: Style::new().bold(),
            finished: Style::new().bold(),
            found: Style::new().bold(),
        }
    }

    fn resolve(views: &ViewStyles) -> Self {
        let base = Self::new();
        let chosen = views.style(t::LIST_SELECTED, base.chosen);
        let chosen = if views.color() {
            chosen
        } else {
            chosen.reversed()
        };
        Self {
            header: views.style(t::LIST_HEADER, base.header),
            group: views.style(t::LIST_MUTED, base.group),
            marker: views.style(t::LIST_SELECTED, base.marker),
            dim: views.style(t::LIST_MUTED, base.dim),
            notice: views.style(t::LIST_EMPTY, base.notice),
            footer: views.style(t::LIST_MUTED, base.footer),
            chosen,
            row: views.style(t::LIST_ROW, base.row),
            divider: views.style(t::LIST_DIVIDER, base.divider),
            running: views.style(t::LIST_RUNNING, base.running),
            finished: views.style(t::LIST_SUCCESS, base.finished),
            found: views.style(t::PICKER_ROW_MATCH, base.found),
        }
    }
}

impl Default for PickerTheme {
    fn default() -> Self {
        Self::new()
    }
}

/// Draws the picker state inside the overlay closure.
pub struct SessionPickerView;

impl SessionPickerView {
    /// Resolve a terminal coordinate to the session row drawn at that position.
    pub fn hit_test(state: &PickerState, area: Rect, column: u16, row: u16) -> Option<&RowKey> {
        if area.width < MIN_WIDTH
            || area.height < MIN_HEIGHT
            || !matches!(state.mode(), PickerMode::List | PickerMode::Search)
            || state.foreign().is_some()
        {
            return None;
        }
        let rows = state.visible_rows();
        let layout = DirectoryLayout::new(state, area, !rows.is_empty());
        if !layout.rows.contains(Position::new(column, row)) {
            return None;
        }
        let (body, cursor) = body_lines(state, &rows);
        let window = body_window(state, &body, cursor, layout.rows.height);
        let line = usize::from(row - layout.rows.y);
        if line >= window.height {
            return None;
        }
        match body.get(window.offset + line) {
            Some(BodyLine::Row { row, .. }) => Some(&row.key),
            Some(BodyLine::Found(found)) => Some(&found.row.key),
            _ => None,
        }
    }

    /// Draw the picker with the active theme and terminal glyph constraints.
    pub fn draw_with_theme(
        state: &PickerState,
        area: Rect,
        buf: &mut Buffer,
        now: f64,
        views: &ViewStyles,
    ) {
        Self::draw_with_keys(state, area, buf, now, views, &PutAwayKeys::default());
    }

    /// Draw the picker and name the keys that a person has set.
    pub fn draw_with_keys(
        state: &PickerState,
        area: Rect,
        buf: &mut Buffer,
        now: f64,
        views: &ViewStyles,
        keys: &PutAwayKeys,
    ) {
        let theme = PickerTheme::resolve(views);
        Self::draw_directory(state, area, buf, now, &theme, Some(views), keys);
        views.finish(area, buf, t::LIST_BACKGROUND, true);
    }

    /// Draw the picker into the area. Nothing outside the area is touched.
    pub fn draw(state: &PickerState, area: Rect, buf: &mut Buffer, now: f64, theme: &PickerTheme) {
        let keys = PutAwayKeys::default();
        Self::draw_directory(state, area, buf, now, theme, None, &keys);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_directory(
        state: &PickerState,
        area: Rect,
        buf: &mut Buffer,
        now: f64,
        theme: &PickerTheme,
        views: Option<&ViewStyles>,
        keys: &PutAwayKeys,
    ) {
        let area = area.intersection(buf.area);
        if area.is_empty() {
            return;
        }
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                buf[(x, y)].reset();
            }
        }
        if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
            let width = usize::from(area.width);
            buf.set_stringn(area.x, area.y, cut(TOO_SMALL, width), width, theme.notice);
            return;
        }

        if let Some(foreign) = state.foreign() {
            let is_opening = matches!(state.mode(), PickerMode::Waiting(_));
            super::foreign::draw(foreign, is_opening, area, buf, now, theme, views);
            return;
        }

        let banners = state.banners();
        let rows = state.visible_rows();
        let selected = state.selected();
        let dialog = match state.mode() {
            PickerMode::Export(dialog) => Some(dialog.clone()),
            _ => None,
        };
        let layout = DirectoryLayout::new(state, area, !rows.is_empty());
        let list = layout.list;
        let details = layout.details;
        // The rows below the titles come later and change nothing in the columns above.
        let titles = match rows.len() - state.found().len() {
            0 => &rows[..],
            titles => &rows[..titles],
        };
        let rich = state.folder_filter() || titles.iter().any(|row| row.details.is_some());
        let columns = RowColumns::new(&rows, list.width, rich);

        draw_header(state, &rows, area, buf, theme, views);
        let banner_count = usize::from(layout.banners);
        for (offset, banner) in banners.iter().take(banner_count).enumerate() {
            let y = area.y + 1 + u16::try_from(offset).unwrap_or(0);
            let text = cut(&banner_line(banner), usize::from(area.width) - 1);
            buf.set_stringn(
                area.x,
                y,
                format!(" {text}"),
                usize::from(area.width),
                theme.notice,
            );
        }

        if let Some(search_row) = layout.search_row {
            let query = query_text(state);
            let prompt = if state.server_search() {
                "Search titles and IDs"
            } else {
                "Search"
            };
            let (label, token, fallback) = if matches!(state.mode(), PickerMode::Search) {
                (
                    format!(" {prompt}  {query}{CARET}"),
                    t::PICKER_FILTER_TEXT,
                    theme.row,
                )
            } else if !query.is_empty() {
                (
                    format!(" {prompt}  {query}"),
                    t::PICKER_FILTER_TEXT,
                    theme.row,
                )
            } else {
                (
                    format!(" {prompt}  Press / to filter"),
                    t::PICKER_FILTER_PLACEHOLDER,
                    theme.dim,
                )
            };
            let style = views.map_or(fallback, |views| views.style(token, fallback));
            if let Some(views) = views {
                buf.set_style(
                    Rect::new(area.x, search_row, area.width, 1),
                    views.style(t::PICKER_FILTER_BACKGROUND, Style::new()),
                );
            }
            let width = usize::from(area.width);
            buf.set_stringn(area.x, search_row, cut(&label, width), width, style);
        }

        if list.y < layout.rows.y {
            let header = columns.header();
            buf.set_stringn(list.x, list.y, header, usize::from(list.width), theme.group);
        }

        let (body, cursor) = body_lines(state, &rows);
        let window = body_window(state, &body, cursor, layout.rows.height);
        let foreground = foreground_key(state);
        let active_views = views.filter(|views| views.active());
        let selected_key = selected.map(|row| &row.key);
        let shown = body.iter().skip(window.offset).take(window.height);
        for (index, line) in shown.enumerate() {
            let y = layout.rows.y + u16::try_from(index).unwrap_or(0);
            let row = Rect::new(list.x, y, list.width, 1);
            if let BodyLine::Found(found) = line {
                let line = found::found_line(found, list.width, theme);
                buf.set_line(list.x, y, &line, list.width);
                continue;
            }
            let chosen =
                matches!(line, BodyLine::Row { row, .. } if selected_key == Some(&row.key));
            if chosen && active_views.is_none() {
                buf.set_style(row, theme.chosen);
            }
            let has_finished = matches!(line, BodyLine::Row { row, .. } if state.has_finished(row));
            let line = draw_body_line(
                line,
                has_finished,
                &columns,
                selected_key,
                foreground.as_ref(),
                now,
                theme,
            );
            buf.set_line(list.x, y, &line, list.width);
            if chosen && let Some(views) = active_views {
                chrome::selected_row(buf, row, views, t::LIST_SELECTED);
            }
        }

        if let Some(row) = selected.filter(|_| !details.is_empty()) {
            let is_found = state.is_on_found();
            draw_details(
                row,
                is_found,
                state.has_finished(row),
                foreground.as_ref(),
                now,
                details,
                buf,
                theme,
                views,
            );
        }

        let notice_row = area.bottom().saturating_sub(2);
        let footer_row = area.bottom().saturating_sub(1);
        let mark = window.mark(layout.rows, notice_row);
        if let Some((text, y)) = &mark {
            draw_mark(
                text,
                Rect::new(list.x, *y, list.width, 1),
                buf,
                theme,
                views,
            );
        }
        match &dialog {
            Some(dialog) => {
                draw_export_dialog(dialog, &rows, state.save_folder(), area, buf, theme, views);
            }
            None => {
                let foot = foot(state, keys, area);
                if let Some(foot) = &foot {
                    foot.draw(area, buf, views, theme.notice);
                } else if let Some(notice) = notice_line(state) {
                    let text = cut(&notice, usize::from(area.width) - 1);
                    buf.set_stringn(
                        area.x,
                        notice_row,
                        format!(" {text}"),
                        usize::from(area.width),
                        theme.notice,
                    );
                } else if area.width >= 48
                    && matches!(state.mode(), PickerMode::List)
                    && mark.is_none_or(|(_, y)| y != notice_row)
                {
                    draw_hints(
                        &actions(state, keys, area.width - 1),
                        Rect::new(area.x + 1, notice_row, area.width - 1, 1),
                        views,
                        theme.footer,
                        buf,
                    );
                }
                if !foot.is_some_and(|foot| foot.asks())
                    && let Some(footer) = footer_text(state.mode(), area.width)
                {
                    let text = cut(footer, usize::from(area.width) - 1);
                    draw_hints(
                        &format!(" {text}"),
                        Rect::new(area.x, footer_row, area.width, 1),
                        views,
                        theme.footer,
                        buf,
                    );
                }
            }
        }
    }
}

/// The part of the body that fits in `height` rows.
fn body_window(
    state: &PickerState,
    body: &[BodyLine<'_>],
    cursor: Option<usize>,
    height: u16,
) -> Window {
    let are_sessions: Vec<bool> = body
        .iter()
        .map(|line| matches!(line, BodyLine::Row { .. }))
        .collect();
    let lines = Lines {
        are_sessions: &are_sessions,
        cursor,
        has_tail: state.is_on_found(),
        has_more: state.has_more(),
    };
    let has_spare = matches!(state.mode(), PickerMode::List | PickerMode::Search)
        && notice_line(state).is_none();
    Window::new(&lines, height, has_spare)
}

/// Draw the line that says which rows are on the screen.
pub(super) fn draw_mark(
    text: &str,
    row: Rect,
    buf: &mut Buffer,
    theme: &PickerTheme,
    views: Option<&ViewStyles>,
) {
    let style = views.map_or(theme.dim, |views| {
        views.style(t::PICKER_SCROLLBAR, theme.dim)
    });
    let width = usize::from(row.width);
    buf.set_stringn(row.x, row.y, format!(" {text}"), width, style);
}

struct DirectoryLayout {
    /// How many banners stand above the list.
    banners: u16,
    list: Rect,
    details: Rect,
    rows: Rect,
    search_row: Option<u16>,
}

impl DirectoryLayout {
    fn new(state: &PickerState, area: Rect, has_rows: bool) -> Self {
        // The export dialog takes the notice row and the footer row, and one row more.
        let dialog_rows = u16::from(matches!(state.mode(), PickerMode::Export(_)));
        // A question and a long sentence take rows from the list, so that the cursor stays in
        // sight. The names of the keys make no difference in height that matters here.
        let foot_rows = foot(state, &PutAwayKeys::default(), area).map_or(0, |foot| {
            foot.height().saturating_sub(1 + u16::from(foot.asks()))
        });
        let dialog_rows = dialog_rows.max(foot_rows);
        let search = (area.width >= 48 && area.height >= 12)
            || !state.query().is_empty()
            || matches!(state.mode(), PickerMode::Search);
        let column_header = area.height >= 12 && has_rows;
        // The header, the search line, the two last lines and one row of the list come first.
        let room = area
            .height
            .saturating_sub(4 + u16::from(search) + dialog_rows);
        let banners = (state.banners().len().min(2) as u16).min(room);
        let body_top = area.y + 1 + banners + u16::from(search);
        let body = Rect::new(
            area.x,
            body_top,
            area.width,
            area.bottom()
                .saturating_sub(2 + dialog_rows)
                .saturating_sub(body_top),
        );
        let (list, details) = match state.selected() {
            Some(_) if body.width >= 112 && body.height >= 12 => {
                let list_width = body.width - (body.width / 3).clamp(39, 64);
                (
                    Rect::new(body.x, body.y, list_width, body.height),
                    Rect::new(
                        body.x + list_width,
                        body.y,
                        body.width - list_width,
                        body.height,
                    ),
                )
            }
            Some(_) if body.width >= 54 && body.height >= 10 => {
                let details_height = if body.height >= 16 { 6 } else { 4 };
                (
                    Rect::new(body.x, body.y, body.width, body.height - details_height),
                    Rect::new(
                        body.x,
                        body.bottom() - details_height,
                        body.width,
                        details_height,
                    ),
                )
            }
            _ => (body, Rect::default()),
        };
        let header_height = u16::from(column_header);
        Self {
            banners,
            list,
            details,
            rows: Rect::new(
                list.x,
                list.y + header_height,
                list.width,
                list.height.saturating_sub(header_height),
            ),
            search_row: search.then_some(body_top - 1),
        }
    }
}

/// The widths of the row line's columns.
struct RowColumns {
    /// The profile column, when it is shown.
    profile: Option<usize>,
    /// Folder and branch share a width so the title still fits in a split view.
    location: Option<usize>,
    rich: bool,
    /// The title column, always shown.
    title: usize,
    /// The model column, when it is shown.
    model: Option<usize>,
    /// The message count column, when it is shown.
    messages: Option<usize>,
}

impl RowColumns {
    /// The columns the width allows, and the width the title gets.
    fn new(rows: &[&DirectoryRow], width: u16, rich: bool) -> Self {
        let location = (rich && width >= 64).then(|| usize::from(width / 6).min(18));
        let profile = if width >= PROFILE_MIN_WIDTH && profile_count(rows) > 1 {
            let widest = rows
                .iter()
                .map(|row| columns(&sanitize(&row.key.profile)))
                .max()
                .unwrap_or(0);
            Some(widest.clamp("Profile".len(), PROFILE_CAP))
        } else {
            None
        };
        let model = if width >= MODEL_MIN_WIDTH && (!rich || width >= 120) {
            let widest = rows
                .iter()
                .map(|row| columns(&sanitize(short_model_text(row.model.as_deref()))))
                .max()
                .unwrap_or(0);
            (widest > 0).then_some(widest.clamp("Model".len(), MODEL_CAP))
        } else {
            None
        };
        let messages =
            (width >= MESSAGE_MIN_WIDTH && (!rich || width >= 104)).then_some(MESSAGE_WIDTH);
        let others = profile.unwrap_or(0) + model.unwrap_or(0) + AGE_WIDTH + messages.unwrap_or(0);
        let shown = 2
            + usize::from(profile.is_some())
            + usize::from(model.is_some())
            + usize::from(messages.is_some());
        let title = usize::from(width)
            .saturating_sub(6)
            .saturating_sub(others + 2 * location.map_or(0, |width| width + 2))
            .saturating_sub(2 * (shown - 1));
        Self {
            profile,
            location,
            rich,
            title,
            model,
            messages,
        }
    }

    fn header(&self) -> String {
        let mut cells = vec![cut("Session", self.title)];
        if let Some(width) = self.profile {
            cells.push(cut("Profile", width));
        }
        if let Some(width) = self.location {
            cells.push(cut("Folder", width));
            cells.push(cut("Branch", width));
        }
        if let Some(width) = self.model {
            cells.push(cut("Model", width));
        }
        cells.push(pad_left(
            if self.rich { "Active" } else { "Started" },
            AGE_WIDTH,
        ));
        if let Some(width) = self.messages {
            cells.push(pad_left("Messages", width));
        }
        format!("     {}", cells.join("  "))
    }
}

/// One line of the body, before it is drawn.
enum BodyLine<'a> {
    /// A group header.
    Group(String),
    /// A session row.
    Row {
        row: &'a DirectoryRow,
        is_found: bool,
    },
    /// The line of a message, below its session.
    Found(&'a Found),
    /// What there is to say about the search in the messages.
    Note(String),
    /// A profile whose list could not be read.
    Unavailable(String, RowOrigin, String),
    /// The empty state.
    Empty(&'static str),
}

/// The body of the list, and the place of the cursor row in it.
fn body_lines<'a>(
    state: &'a PickerState,
    rows: &[&'a DirectoryRow],
) -> (Vec<BodyLine<'a>>, Option<usize>) {
    let selected = state.selected().map(|row| row.key.clone());
    let titles = &rows[..rows.len() - state.found().len()];
    let mut lines = Vec::new();
    let mut cursor = None;
    for (origin, label) in [
        (RowOrigin::Live, "Live"),
        (RowOrigin::Stored, "Earlier"),
        (RowOrigin::Archived, "Archived"),
    ] {
        let group: Vec<&DirectoryRow> = titles
            .iter()
            .copied()
            .filter(|row| row.origin == origin)
            .collect();
        if group.is_empty() {
            continue;
        }
        lines.push(BodyLine::Group(format!(" {label} ({})", group.len())));
        for row in group {
            if selected.as_ref() == Some(&row.key) {
                cursor = Some(lines.len());
            }
            lines.push(BodyLine::Row {
                row,
                is_found: false,
            });
        }
    }
    let heading = found::heading(state, state.found().len());
    if titles.is_empty() {
        lines.push(BodyLine::Empty(if state.shows_archived() {
            " No archived conversations."
        } else if heading.is_some() && state.pending_profile().is_some() {
            " Searching titles and IDs\u{2026}"
        } else if heading.is_some() {
            " No titles or IDs match."
        } else {
            " No sessions found."
        }));
    }
    lines.extend(heading.map(BodyLine::Group));
    for found in state.found() {
        let row = &found.row;
        if selected.as_ref() == Some(&row.key) {
            cursor = Some(lines.len());
        }
        lines.push(BodyLine::Row {
            row,
            is_found: true,
        });
        lines.push(BodyLine::Found(found));
    }
    lines.extend(found::notes(state).into_iter().map(BodyLine::Note));
    let unavailable = state.unavailable();
    if !unavailable.is_empty() {
        lines.push(BodyLine::Group(" Unavailable".to_owned()));
        lines.extend(
            unavailable
                .into_iter()
                .map(|(profile, origin, reason)| BodyLine::Unavailable(profile, origin, reason)),
        );
    }
    (lines, cursor)
}

/// The drawn text of one body line.
fn draw_body_line(
    line: &BodyLine<'_>,
    has_finished: bool,
    columns: &RowColumns,
    selected: Option<&RowKey>,
    foreground: Option<&RowKey>,
    now: f64,
    theme: &PickerTheme,
) -> Line<'static> {
    match line {
        BodyLine::Group(text) => Line::from(text.clone()).style(theme.group),
        BodyLine::Empty(text) => Line::from(*text).style(theme.notice),
        BodyLine::Unavailable(profile, origin, reason) => {
            let scope = match origin {
                RowOrigin::Live => "live",
                RowOrigin::Stored => "earlier",
                RowOrigin::Archived => "archived",
            };
            Line::from(format!(
                "   {}: could not list {scope} sessions ({}).",
                sanitize(profile),
                sanitize(reason)
            ))
            .style(theme.dim)
        }
        BodyLine::Note(text) => Line::from(text.clone()).style(theme.dim),
        BodyLine::Found(_) => Line::default(),
        BodyLine::Row { row, is_found } => {
            let is_selected = selected == Some(&row.key);
            let is_foreground = foreground == Some(&row.key);
            let mark = title_mark(row, *is_found, has_finished, columns.title);
            let glyph = if is_foreground {
                ("\u{25cf} ", theme.running)
            } else if row.running {
                ("\u{25d0} ", theme.running)
            } else if has_finished {
                ("\u{2713} ", theme.finished)
            } else {
                ("  ", Style::new())
            };
            row_line(row, glyph, &mark, columns, is_selected, now, theme)
        }
    }
}

/// The line of one session row.
fn row_line(
    row: &DirectoryRow,
    (glyph, glyph_style): (&'static str, Style),
    mark: &str,
    columns: &RowColumns,
    is_selected: bool,
    now: f64,
    theme: &PickerTheme,
) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = vec![Span::raw(" ")];
    spans.push(Span::styled(
        if is_selected { "\u{25b8} " } else { "  " }.to_owned(),
        if is_selected {
            theme.marker
        } else {
            Style::new()
        },
    ));
    spans.push(Span::styled(
        glyph,
        if is_selected {
            Style::new()
        } else {
            glyph_style
        },
    ));

    let mut cells: Vec<Span<'static>> = Vec::new();
    cells.push(Span::styled(
        title_cell(row, mark, columns.title),
        if row.title.is_empty() && !is_selected {
            theme.dim
        } else {
            Style::new()
        },
    ));
    let secondary = if is_selected { Style::new() } else { theme.dim };
    if let Some(width) = columns.profile {
        cells.push(Span::styled(cut(&row.key.profile, width), secondary));
    }
    if let Some(width) = columns.location {
        let details = row.details.as_deref();
        let folder = details
            .and_then(|info| info.cwd.as_deref().or(info.workspace.as_deref()))
            .and_then(|path| path.rsplit(['/', '\\']).find(|part| !part.is_empty()))
            .unwrap_or("—");
        cells.push(Span::styled(cut(folder, width), secondary));
        cells.push(Span::styled(
            cut(
                details
                    .and_then(|info| info.git_branch.as_deref())
                    .unwrap_or("—"),
                width,
            ),
            secondary,
        ));
    }
    if let Some(width) = columns.model {
        cells.push(Span::styled(
            cut(short_model_text(row.model.as_deref()), width),
            secondary,
        ));
    }
    cells.push(Span::styled(
        pad_left(&format_age(row.activity(), now), AGE_WIDTH),
        secondary,
    ));
    if let Some(width) = columns.messages {
        cells.push(Span::styled(
            pad_left(&row.message_count.to_string(), width),
            secondary,
        ));
    }

    for (index, cell) in cells.into_iter().enumerate() {
        if index > 0 {
            spans.push(Span::raw("  "));
        }
        spans.push(cell);
    }
    Line::from(spans).style(if is_selected { theme.chosen } else { theme.row })
}

/// The program an import came from. It can only be read, and going on makes another session.
fn imported_from(row: &DirectoryRow) -> Option<ForeignSource> {
    ForeignSource::of_import(row.source.as_deref()?)
}

/// What the title does not say: that a conversation finished while Talaria was closed, is
/// archived, or an import. A copy has the same title with an addition.
fn title_mark(row: &DirectoryRow, is_found: bool, has_finished: bool, width: usize) -> String {
    let mut marks = Vec::new();
    if let Some(source) = imported_from(row) {
        marks.extend([
            format!(" · read-only import from {}", source.label()),
            " · read-only import".to_owned(),
            " · import".to_owned(),
        ]);
    }
    if is_found && row.origin == RowOrigin::Archived {
        let archived = " · archived";
        for mark in &mut marks {
            mark.insert_str(0, archived);
        }
        marks.push(archived.to_owned());
    }
    if has_finished {
        marks.push(" · finished".to_owned());
    }
    marks
        .into_iter()
        .find(|mark| columns(mark) + 12 <= width)
        .unwrap_or_default()
}

fn title_cell(row: &DirectoryRow, mark: &str, width: usize) -> String {
    let title = session_title(row);
    let used = columns(&sanitize(title)).min(width - columns(mark));
    cut(&format!("{}{mark}", cut(title, used)), width)
}

fn session_title(row: &DirectoryRow) -> &str {
    if row.title.is_empty() {
        row.details
            .as_deref()
            .and_then(|info| info.preview.as_deref())
            .filter(|text| !text.is_empty())
            .unwrap_or(UNTITLED)
    } else {
        &row.title
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_details(
    row: &DirectoryRow,
    is_found: bool,
    has_finished: bool,
    foreground: Option<&RowKey>,
    now: f64,
    mut area: Rect,
    buf: &mut Buffer,
    theme: &PickerTheme,
    views: Option<&ViewStyles>,
) {
    let side = area.height >= 12;
    if side {
        let divider = views.map_or("│", |views| views.divider_symbol("│"));
        let divider_style = views.map_or(theme.divider, |views| {
            views.style(t::PICKER_DETAIL_DIVIDER, theme.divider)
        });
        for y in area.y..area.bottom() {
            buf.set_stringn(area.x, y, divider, 1, divider_style);
        }
    }
    let inset = if side { 2 } else { 1 };
    area.x += inset;
    area.width -= inset;
    let (label_style, value_style, title) = if let Some(views) = views {
        buf.set_style(area, views.style(t::PICKER_DETAIL_BACKGROUND, Style::new()));
        (
            views.style(t::PICKER_DETAIL_LABEL, theme.dim),
            views.style(t::PICKER_DETAIL_VALUE, theme.row),
            chrome::header(views, "Selected session", t::PICKER_TITLE, theme.group),
        )
    } else {
        (
            theme.dim,
            theme.row,
            Line::styled("Selected session", theme.group),
        )
    };
    draw_detail_line(title, area, 0, buf);

    // Reserve the last lines before wrapping a long title, model or identifier.
    let details = row.details.as_deref();
    for (label, text) in [
        (
            "Last reply",
            details.and_then(|info| info.last_reply.as_deref()),
        ),
        (
            "First prompt",
            details.and_then(|info| info.preview.as_deref()),
        ),
    ] {
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            let label = format!("{label:<14}");
            let available = usize::from(area.width).saturating_sub(columns(&label));
            let line = Line::from(vec![
                Span::styled(label, label_style),
                Span::styled(cut(text, available), value_style),
            ]);
            draw_detail_line(line, area, area.height - 1, buf);
            area.height -= 1;
        }
    }

    let status = if foreground == Some(&row.key) {
        "Current session"
    } else if row.running {
        "Running"
    } else if has_finished {
        "Finished while Talaria was closed"
    } else {
        match row.origin {
            RowOrigin::Archived => "Archived",
            _ if is_found => "Found in its messages",
            RowOrigin::Live => "Live",
            RowOrigin::Stored => "Earlier",
        }
    };
    let age = format_age(row.activity(), now);
    let age_label = if details.is_some_and(|info| info.last_active_at.is_some()) {
        "Active"
    } else {
        "Started"
    };
    let messages = row.message_count.to_string();
    let import = imported_from(row).map(|source| format!("{}, read-only import", source.label()));
    let source = import
        .as_deref()
        .or(row.source.as_deref())
        .filter(|source| !source.is_empty())
        .unwrap_or("—");
    let model = row
        .model
        .as_deref()
        .filter(|model| !model.is_empty())
        .unwrap_or("—");
    if side {
        let mut y = 1;
        for part in detail_rows(session_title(row), area.width, 2) {
            draw_detail_line(Line::styled(part, theme.header), area, y, buf);
            y += 1;
        }
        y += 1;
        let fields = [
            ("Status", status),
            ("Model", model),
            ("Profile", row.key.profile.as_str()),
            (age_label, &age),
            ("Messages", &messages),
            ("Session ID", &row.key.session_id),
            ("Source", source),
        ];
        let width = usize::from(area.width);
        let label_width = 11;
        for (index, (label, value)) in fields.into_iter().enumerate() {
            if y >= area.height {
                break;
            }
            let value = sanitize(value);
            let remaining_fields = fields.len() - index - 1;
            let available = usize::from(area.height - y).saturating_sub(remaining_fields);
            if columns(&value) > width - label_width && available >= 2 {
                draw_detail_line(Line::styled(label, label_style), area, y, buf);
                y += 1;
                for part in detail_rows(&value, area.width, available - 1) {
                    draw_detail_line(Line::styled(part, value_style), area, y, buf);
                    y += 1;
                }
            } else {
                let line = Line::from(vec![
                    Span::styled(format!("{label:<label_width$}"), label_style),
                    Span::styled(cut(&value, width - label_width), value_style),
                ]);
                draw_detail_line(line, area, y, buf);
                y += 1;
            }
        }
    } else {
        let width = usize::from(area.width);
        let model_rows = if area.height >= 6 { 2 } else { 1 };
        let mut y = 1;
        for part in detail_rows(model, area.width - 7, model_rows) {
            let line = Line::from(vec![
                Span::styled(if y == 1 { "Model  " } else { "       " }, label_style),
                Span::styled(part, value_style),
            ]);
            draw_detail_line(line, area, y, buf);
            y += 1;
        }
        let profile = format!("{} · {status}", sanitize(&row.key.profile));
        let source = format!(
            "{} · {messages} messages · {age_label} {age}",
            sanitize(source)
        );
        let mut fields = [
            ("Profile  ", profile.as_str()),
            ("Source  ", source.as_str()),
            ("Session ID  ", &row.key.session_id),
        ];
        // Keep the identifier visible when previews leave only two lines.
        if details.is_some() && area.height.saturating_sub(y) == 2 {
            fields.swap(1, 2);
        }
        for (offset, (label, value)) in (y..area.height).zip(fields) {
            let line = Line::from(vec![
                Span::styled(label, label_style),
                Span::styled(cut(value, width - columns(label)), value_style),
            ]);
            draw_detail_line(line, area, offset, buf);
        }
    }
}

pub(super) fn detail_rows(text: &str, width: u16, maximum: usize) -> Vec<String> {
    let mut rows = word_wrapped(&sanitize(text), width);
    if rows.len() > maximum {
        rows.truncate(maximum);
        if let Some(last) = rows.last_mut() {
            *last = cut(&format!("{last}…"), usize::from(width));
        }
    }
    rows
}

fn draw_detail_line(line: Line<'_>, area: Rect, offset: u16, buf: &mut Buffer) {
    buf.set_line(area.x, area.y + offset, &line, area.width);
}

/// The header line: the count on the left, the loading state on the right.
fn draw_header(
    state: &PickerState,
    rows: &[&DirectoryRow],
    area: Rect,
    buf: &mut Buffer,
    theme: &PickerTheme,
    views: Option<&ViewStyles>,
) {
    let width = usize::from(area.width);
    let scope = if state.folder_filter() {
        match state.list_request().scope {
            FolderScope::ThisFolder => " · this folder (→ all)",
            FolderScope::AllFolders => " · all folders (← this folder)",
        }
    } else {
        ""
    };
    let left = format!(
        " {} \u{b7} {}{scope} \u{b7} {} shown",
        if state.shows_archived() {
            "Archived conversations"
        } else {
            "Sessions"
        },
        filter_text(state),
        rows.len()
    );
    // The right hand text is left out when the left text, two spaces and it do
    // not fit in the width.
    let right = right_text(state, rows).filter(|text| columns(&left) + 2 + columns(text) <= width);
    let left = cut(&left, width - 1);
    let title = match views {
        Some(views) => chrome::header(views, &left, t::LIST_HEADER, theme.header),
        None => Line::styled(left, theme.header),
    };
    buf.set_line(area.x, area.y, &title, area.width - 1);
    if let Some(right) = right {
        let right_width = columns(&right);
        let right_cols = u16::try_from(right_width).unwrap_or(area.width);
        let x = area
            .x
            .saturating_add(area.width.saturating_sub(right_cols.min(area.width)));
        let room = usize::from(area.right().saturating_sub(x));
        buf.set_stringn(x, area.y, right, right_width.min(room), theme.header);
    }
}

/// The header's right hand text, if any.
fn right_text(state: &PickerState, rows: &[&DirectoryRow]) -> Option<String> {
    let rows = &rows[..rows.len() - state.found().len()];
    if rows.is_empty() {
        return state
            .pending_profile()
            .map(|profile| format!("Loading {}\u{2026}", sanitize(profile)));
    }
    if shows_cached_rows(state, rows) {
        return Some("Refreshing\u{2026}".to_owned());
    }
    None
}

/// Whether the rows on screen are the cached ones.
///
/// A row whose profile and scope has not answered yet is a row from the
/// previous listing, so the list is being read again under the operator.
fn shows_cached_rows(state: &PickerState, rows: &[&DirectoryRow]) -> bool {
    let loads = state.loads();
    rows.iter().any(|row| {
        matches!(
            loads.get(&(row.key.profile.clone(), row.origin)),
            Some(ProfileLoad::Pending)
        )
    })
}

/// The notice line, if any. The text carries no margin.
fn notice_line(state: &PickerState) -> Option<String> {
    match state.mode() {
        PickerMode::Rename(editor) => Some(rename_line(editor)),
        PickerMode::Search => None,
        PickerMode::Waiting(waiting) => Some(waiting_line(waiting)),
        _ => state.notice().map(|notice| sanitize(notice).into_owned()),
    }
}

/// The rename editor: the old title, then the text with the caret in it.
///
/// The caret is a character index into the raw editor text. Each side is
/// sanitized on its own so a stand-in that is wider than one character cannot
/// leave the caret in the middle of that stand-in.
fn rename_line(editor: &LineEditor) -> String {
    let caret = editor.caret.min(editor.text.chars().count());
    let at = editor
        .text
        .char_indices()
        .nth(caret)
        .map(|(index, _)| index)
        .unwrap_or(editor.text.len());
    let (head, tail) = editor.text.split_at(at);
    format!(
        "New title for \"{}\": {}{}{}",
        sanitize(&editor.original_title),
        sanitize(head),
        CARET,
        sanitize(tail)
    )
}

/// The notice of a call that runs.
fn waiting_line(waiting: &WaitingFor) -> String {
    match waiting {
        WaitingFor::Rename(_) => "Renaming\u{2026}".to_owned(),
        WaitingFor::Branch => "Branching\u{2026}".to_owned(),
        WaitingFor::Export(_) => "Exporting\u{2026}".to_owned(),
        WaitingFor::Open(_) => "Opening\u{2026}".to_owned(),
    }
}

/// The footer of the mode the picker is in.
fn footer_text(mode: &PickerMode, width: u16) -> Option<&'static str> {
    match mode {
        PickerMode::Search => Some(FOOTER_SEARCH),
        PickerMode::Rename(_) => Some(FOOTER_RENAME),
        _ if width >= 58 => Some(FOOTER),
        _ if width >= 35 => Some(FOOTER_NARROW),
        _ => Some("Enter open · Esc close"),
    }
}

/// The keys that work on the list, as many as fit. The key sheet has all of them.
fn actions(state: &PickerState, keys: &PutAwayKeys, width: u16) -> String {
    let some = |key: &str| Some(key.to_owned());
    let (rename, branch, export) = (some("r"), some("b"), some("e"));
    let (refresh, source) = (some("Ctrl+R"), some("s"));
    let (end, archive, archived) = (&keys.end, &keys.archive, &keys.archived);
    let lists: &[&[(&Option<String>, &str)]] = match (state.selected(), state.shows_archived()) {
        (Some(_), false) => &[
            &[
                (&rename, "rename"),
                (&branch, "branch"),
                (&export, "export"),
                (end, "end"),
                (archive, "archive"),
                (archived, "archived"),
                (&refresh, "refresh"),
                (&source, "Claude Code, Codex"),
            ],
            &[
                (&rename, "rename"),
                (&branch, "branch"),
                (&export, "export"),
                (end, "end"),
                (archive, "archive"),
                (archived, "archived"),
                (&source, "source"),
            ],
            &[
                (&export, "export"),
                (end, "end"),
                (archive, "archive"),
                (archived, "archived"),
                (&source, "source"),
            ],
            &[(end, "end"), (archive, "archive"), (archived, "archived")],
        ],
        (None, false) => &[&[(archived, "archived"), (&source, "Claude Code, Codex")]],
        (Some(_), true) => &[
            &[
                (archive, "take it back"),
                (archived, "back to the sessions"),
                (&rename, "rename"),
                (&export, "export"),
                (&refresh, "refresh"),
            ],
            &[
                (archive, "take it back"),
                (archived, "back to the sessions"),
            ],
        ],
        (None, true) => &[&[(archived, "back to the sessions")]],
    };
    let mut line = String::new();
    for list in lists {
        line = hints(list);
        if columns(&line) <= usize::from(width) {
            break;
        }
    }
    line
}

/// Whether all of the question before an end or an archive is on the screen.
#[must_use]
pub fn is_put_away_whole(state: &PickerState, area: Rect) -> bool {
    area.width >= MIN_WIDTH
        && area.height >= MIN_HEIGHT
        && state
            .put_away()
            .question()
            .is_some_and(|text| crate::put_away::shows_whole(&text, area))
}

/// The question or the sentence about an end or an archive, while the list is in front.
fn foot(state: &PickerState, keys: &PutAwayKeys, area: Rect) -> Option<Foot> {
    if !matches!(state.mode(), PickerMode::List) || state.foreign().is_some() {
        return None;
    }
    Foot::of(state.put_away(), keys, area)
}

pub(super) fn draw_hints(
    text: &str,
    area: Rect,
    views: Option<&ViewStyles>,
    fallback: Style,
    buf: &mut Buffer,
) {
    let line = match views {
        Some(views) => chrome::hints(views, text, t::LIST_MUTED, fallback),
        None => Line::styled(text, fallback),
    };
    buf.set_line(area.x, area.y, &line, area.width);
}

/// The three lines of the export dialog: the title, the formats and the file.
fn draw_export_dialog(
    dialog: &ExportDialog,
    rows: &[&DirectoryRow],
    save_folder: &str,
    area: Rect,
    buf: &mut Buffer,
    theme: &PickerTheme,
    views: Option<&ViewStyles>,
) {
    let dialog_area = Rect::new(area.x, area.bottom() - 3, area.width, 3);
    let style = |token, fallback| views.map_or(fallback, |views| views.style(token, fallback));
    buf.set_style(dialog_area, style(t::DIALOG_BACKGROUND, Style::new()));
    let width = usize::from(area.width) - 1;
    let title = rows
        .iter()
        .find(|row| row.key == dialog.key)
        .map(|row| row.title.clone())
        .unwrap_or_default();
    let title = if title.is_empty() {
        UNTITLED.to_owned()
    } else {
        title
    };
    let heading = cut(&format!("Export \"{}\"", sanitize(&title)), width);
    buf.set_stringn(
        area.x,
        area.bottom().saturating_sub(3),
        format!(" {heading}"),
        usize::from(area.width),
        style(t::DIALOG_TITLE, theme.notice),
    );

    let mut spans: Vec<Span<'static>> = vec![Span::raw(" Format: ")];
    for (index, (key, format, label)) in [
        ("m", ExportFormat::Markdown, ExportFormat::Markdown.label()),
        ("j", ExportFormat::Json, ExportFormat::Json.label()),
        ("h", ExportFormat::Html, ExportFormat::Html.label()),
    ]
    .into_iter()
    .enumerate()
    {
        if index > 0 {
            spans.push(Span::raw("   "));
        }
        spans.push(Span::styled(
            format!("[{key}] "),
            style(t::DIALOG_KEY, Style::new()),
        ));
        let format_style = if dialog.format == format {
            style(t::DIALOG_SELECTION, theme.chosen)
        } else {
            Style::new()
        };
        spans.push(Span::styled(label.to_owned(), format_style));
    }
    spans.push(Span::raw("          "));
    let secrets = if dialog.redact {
        "Secrets: redacted (x to include them)"
    } else {
        "Secrets: included (x to redact them)"
    };
    spans.push(Span::styled(secrets, style(t::DIALOG_MUTED, Style::new())));
    let formats = Line::from(spans).style(style(t::DIALOG_TEXT, Style::new()));
    let formats = cut_line(&formats, width);
    buf.set_line(
        area.x,
        area.bottom().saturating_sub(2),
        &formats,
        area.width,
    );

    // The dialog names the folder the export really goes to.
    let path = format!(
        "{}/{}",
        sanitize(save_folder),
        fallback_name(&dialog.key.session_id, dialog.format)
    );
    let saves = cut(
        &format!("Saves to {path} \u{b7} Enter export \u{b7} Esc cancel"),
        width,
    );
    let saves = format!(" {saves}");
    let footer = match views {
        Some(views) => chrome::hints(views, &saves, t::DIALOG_MUTED, theme.notice),
        None => Line::styled(saves, theme.notice),
    };
    buf.set_line(area.x, area.bottom() - 1, &footer, area.width);
}

/// The banner line of one banner.
///
/// The scope note already reads as a sentence. The side failure carries only a
/// reason, so the sentence around it is built here.
fn banner_line(banner: &str) -> String {
    let text = sanitize(banner);
    if text.starts_with(SCOPE_NOTE_PREFIX) || text.starts_with(SIDE_FAILURE_PREFIX) {
        return text.into_owned();
    }
    format!("Could not reach Hermes to list sessions ({text}). Ctrl+R tries again.")
}

/// The number of profiles the visible rows carry.
fn profile_count(rows: &[&DirectoryRow]) -> usize {
    let mut names: Vec<&str> = Vec::new();
    for row in rows {
        if !names.contains(&row.key.profile.as_str()) {
            names.push(row.key.profile.as_str());
        }
    }
    names.len()
}

/// The columns a text takes.
pub(super) fn columns(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// The text cut to `width` columns: the longest prefix of whole characters that
/// fits in `width - 1` columns, then the ellipsis. Text that fits is padded.
///
/// Sanitized first, so the column count is the stand-in width and no control,
/// line separator, or paragraph separator is copied into the result.
pub(super) fn cut(text: &str, width: usize) -> String {
    let clean = sanitize(text);
    let text = clean.as_ref();
    let used = columns(text);
    if used <= width {
        let mut out = text.to_owned();
        out.push_str(&" ".repeat(width - used));
        return out;
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut taken = 0;
    for grapheme in text.graphemes(true) {
        let step = usize::from(grapheme_width(grapheme));
        if taken + step > width - 1 {
            break;
        }
        out.push_str(grapheme);
        taken += step;
    }
    out.push('\u{2026}');
    out.push_str(&" ".repeat(width.saturating_sub(taken + 1)));
    out
}

/// The text in `width` columns, right aligned.
pub(super) fn pad_left(text: &str, width: usize) -> String {
    let used = columns(text);
    if used >= width {
        return cut(text, width);
    }
    format!("{}{text}", " ".repeat(width - used))
}

/// The line cut to `width` columns: the text that fits, then the ellipsis. The
/// styles of the spans are kept.
fn cut_line(line: &Line<'static>, width: usize) -> Line<'static> {
    let used: usize = line
        .spans
        .iter()
        .map(|span| columns(span.content.as_ref()))
        .sum();
    if used <= width {
        return line.clone();
    }
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut taken = 0;
    for span in &line.spans {
        if taken >= width - 1 {
            break;
        }
        let room = width - 1 - taken;
        let (kept, overflow) = split_at_columns(span.content.as_ref(), room);
        taken += columns(&kept);
        if !kept.is_empty() {
            spans.push(Span::styled(kept, span.style));
        }
        if overflow {
            break;
        }
    }
    let style = line.spans.last().map_or(Style::new(), |span| span.style);
    spans.push(Span::styled("\u{2026}".to_owned(), style));
    Line::from(spans).style(line.style)
}

/// The text that fits in `room` columns, and whether the rest did not fit.
fn split_at_columns(text: &str, room: usize) -> (String, bool) {
    let mut kept = String::new();
    let mut used = 0;
    for grapheme in text.graphemes(true) {
        let step = usize::from(grapheme_width(grapheme));
        if used + step > room {
            return (kept, true);
        }
        kept.push_str(grapheme);
        used += step;
    }
    (kept, false)
}

/// The session the foreground holds.
fn foreground_key(state: &PickerState) -> Option<RowKey> {
    state.foreground().cloned()
}

/// The search text, with controls and separators already replaced by stand-ins.
fn query_text(state: &PickerState) -> String {
    sanitize(state.query()).into_owned()
}

/// The profile the filter holds, as the header shows it.
fn filter_text(state: &PickerState) -> String {
    match state.filter() {
        ProfileFilter::All => "all profiles".to_owned(),
        ProfileFilter::One(profile) => format!("profile {}", sanitize(profile)),
    }
}
