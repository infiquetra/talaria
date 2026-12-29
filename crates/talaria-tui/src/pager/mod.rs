//! Full-screen transcript. Issue 222.
//!
//! The pager owns the view state of the transcript: where the body starts, whether it follows the
//! end of the session, how much of each cell is drawn, and the search. It never calls Hermes and
//! never changes the session it shows.

mod doc;
mod older;
mod render;
mod search;
mod times;
pub use render::{TranscriptBody, TranscriptEntry, draw_transcript_body};

use std::borrow::Cow;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Line;
use talaria_core::local_zone::day_text;
use talaria_core::session::Cell;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::history::{CellLines, PlainCellLines, sanitize};
use crate::theme::surfaces::{ViewStyles, tokens as t};

pub use older::PagerOlder;
pub use render::{
    Details, PagerCellLines, PagerTheme, ThemedPagerCellLines, format_duration_fallback,
};
pub use search::{Match, Query, SearchIndex, cell_search_text, find_all, fold, highlight_line};
pub use times::PagerTimes;

use doc::Document;
use render::PaintedRow;
use times::RowLayout;

/// The renderer the pager uses for its own line counts.
static PLAIN: PlainCellLines = PlainCellLines;

/// The line the screen shows when it is too small for a transcript.
const TOO_SMALL: &str = "Window too small for the transcript. q closes.";

/// The key hints, at 100 columns and more.
const FULL_HINT: &str =
    "/ search · n N next/prev · { } prompts · g G top/bottom · t details · q close";

/// Short forms drop whole actions so the close key stays readable beside the cell count.
const SHORT_HINT: &str = "/ search · t details · q close";

/// The banner shown while Hermes waits for an answer.
const WAITING_BANNER: &str =
    "\u{2691} Hermes is waiting for your answer. Press q to go back and answer it.";

/// The banner shown while the link is being re-established.
const RECONNECTING_BANNER: &str =
    "Connection to Hermes lost; reconnecting. The transcript may be behind.";

/// The banner shown when the link dropped.
const DISCONNECTED_BANNER: &str =
    "Disconnected from Hermes. This is what Talaria received before the connection dropped.";

/// The banner shown when Hermes left older history out of the resume.
const TRUNCATED_BANNER: &str =
    "Older summarized history was left out by Hermes to keep the resume reply small.";

/// What a search says beside its hits while older history is missing.
const OLDER_NOT_SEARCHED: &str = " · older history isn't loaded";

/// The columns of a title that a date in the header never takes.
const DATED_TITLE: usize = 16;

/// The most characters one search query may hold.
const QUERY_LIMIT: usize = 256;

/// What the transcript may show about the gateway link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionBanner {
    /// The link is up. No banner.
    Connected,
    /// The link is dialing again.
    Reconnecting,
    /// The link failed or was closed.
    Disconnected,
}

/// Read-only facts for one draw or one key.
#[derive(Clone, Copy, Debug)]
pub struct PagerContext<'a> {
    /// Final cells, then the live tail.
    pub cells: &'a [Cell],
    /// Bumped when the application replaces the session.
    pub source_epoch: u64,
    /// Session title, or empty when it is unknown.
    pub title: &'a str,
    /// A reply is in progress.
    pub running: bool,
    /// An approval, a question or a masked prompt is waiting.
    pub needs_answer: bool,
    /// Link banner.
    pub connection: ConnectionBanner,
    /// Older summarized history was left out of the resume.
    pub history_truncated: bool,
    /// When the messages were said. Without it no time and no date is shown.
    pub times: Option<PagerTimes<'a>>,
    /// The older part of the session, if this session has one.
    pub older: Option<PagerOlder<'a>>,
}

impl<'a> PagerContext<'a> {
    /// The same facts with other cells.
    #[must_use]
    pub fn with_cells<'b>(self, cells: &'b [Cell]) -> PagerContext<'b>
    where
        'a: 'b,
    {
        let older = self.older.map(|older| older.with_own(cells));
        PagerContext {
            cells,
            older,
            ..self
        }
    }

    /// The same facts with the times of the messages.
    #[must_use]
    pub fn with_times(self, times: Option<PagerTimes<'a>>) -> Self {
        Self { times, ..self }
    }

    /// How the rows of one cell are laid out on a screen of this width.
    fn layout(&self, index: usize, width: u16, views: &ViewStyles) -> RowLayout {
        let layout = RowLayout::of(self.said(), &self.all(), index, width, views.active());
        if self.hole() == Some(index) {
            layout.below_hole()
        } else {
            layout
        }
    }

    /// Metadata and heartbeat events can request a refresh without adding any output.
    fn output_extent(&self) -> (usize, usize, bool) {
        let tail = self.cells.last();
        let bytes = match tail {
            Some(Cell::Assistant(cell)) => cell.text.len(),
            Some(Cell::Reasoning(cell)) => cell.text.len(),
            Some(Cell::Tool(cell)) => cell.result.as_ref().map_or(0, String::len),
            _ => 0,
        };
        (self.cells.len(), bytes, tail.is_some_and(Cell::is_final))
    }
}

/// A transcript command after the application has mapped the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PagerAction {
    /// One line up.
    LineUp,
    /// One line down.
    LineDown,
    /// A page up.
    PageUp,
    /// A page down.
    PageDown,
    /// A half a page up.
    HalfPageUp,
    /// A half a page down.
    HalfPageDown,
    /// First cell.
    Top,
    /// Last line.
    Bottom,
    /// Previous message from the person.
    PrevPrompt,
    /// Next message from the person.
    NextPrompt,
    /// Open the search prompt.
    StartSearch,
    /// Next match.
    NextMatch,
    /// Previous match.
    PrevMatch,
    /// Expanded or compact.
    ToggleDetails,
    /// Escape, after the application has decided it is not Control-C.
    Escape,
    /// Close.
    Close,
    /// Copy the finished reply at or below the top cell.
    Copy,
}

/// One edit to the search prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchInput {
    /// One typed character.
    Char(char),
    /// The first line of a paste.
    Paste(String),
    /// Delete the last character.
    Backspace,
    /// Confirm the query.
    Enter,
    /// Cancel the prompt.
    Escape,
}

/// What one key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PagerOutcome {
    /// The transcript stays open.
    Stay {
        /// The screen should be drawn again.
        redraw: bool,
    },
    /// The transcript closed. The agent was not interrupted.
    Close,
    /// Copy the finished reply at or below cell `index`, the cell at the top. The transcript
    /// stays open.
    Copy {
        /// The cell at the top of the transcript.
        index: usize,
    },
}

/// The state of the search prompt while it is open.
#[derive(Clone, Debug)]
struct Typing {
    /// The text typed so far.
    query: String,
    /// Where the view was when the prompt opened.
    anchor: (usize, usize),
    /// Whether the view was following when the prompt opened.
    follow: bool,
    /// The confirmed search the prompt suspended.
    confirmed: Option<Query>,
    /// The matches of the suspended search.
    matches: Vec<Match>,
    /// The current match of the suspended search.
    current: Option<usize>,
    /// Keep the selected search occurrence visible through a layout change.
    locate_match: bool,
}

/// View state for one opening of the transcript.
#[derive(Debug)]
pub struct Pager {
    views: ViewStyles,
    cols: u16,
    rows: u16,
    /// The cell at the top of the body.
    cell_index: usize,
    /// The line of that cell at the top of the body.
    line_in_cell: usize,
    /// Whether the body shows the end of the session.
    follow: bool,
    /// Expanded or compact cells.
    details: Details,
    /// The epoch the view was built from.
    epoch: u64,
    /// Whether new output arrived while the view was not following.
    new_output: bool,
    observed_extent: (usize, usize, bool),
    /// A short note that replaces the key hints in the footer.
    notice: Option<String>,
    /// The search prompt, while it is open.
    typing: Option<Typing>,
    /// The confirmed search.
    confirmed: Option<Query>,
    /// The last confirmed query of this pager.
    last_confirmed: Option<Query>,
    /// The matches of the active search.
    matches: Vec<Match>,
    /// The current match of the active search.
    current: Option<usize>,
    /// Keep the selected search occurrence visible through a layout change.
    locate_match: bool,
    /// The rendered lines of the cells that are final.
    doc: Document,
    /// What the last draw or key left on the screen.
    shown: older::Shown,
    /// The last key goes up where older history is missing.
    wants_older: bool,
}

impl Pager {
    /// Open at the bottom, following, expanded. No position is kept from an earlier opening.
    #[must_use]
    pub fn open(ctx: &PagerContext<'_>, cols: u16, rows: u16, _index: &mut SearchIndex) -> Self {
        let mut pager = Self {
            views: ViewStyles::default(),
            cols,
            rows,
            cell_index: 0,
            line_in_cell: 0,
            follow: true,
            details: Details::Expanded,
            epoch: ctx.source_epoch,
            new_output: false,
            observed_extent: ctx.output_extent(),
            notice: None,
            typing: None,
            confirmed: None,
            last_confirmed: None,
            matches: Vec::new(),
            current: None,
            locate_match: false,
            doc: Document::new(),
            shown: older::Shown::default(),
            wants_older: false,
        };
        pager.snap_to_bottom(ctx, &PLAIN);
        pager.doc.clear();
        pager.remember(ctx);
        pager
    }

    /// Apply one mapped key.
    pub fn handle_action(
        &mut self,
        action: PagerAction,
        ctx: &PagerContext<'_>,
        index: &mut SearchIndex,
    ) -> PagerOutcome {
        let result = self.handle_action_with_renderer(action, ctx, index, &PLAIN);
        self.doc.clear();
        result
    }

    /// Apply a key using the same renderer that draws the transcript.
    pub fn handle_action_with_renderer(
        &mut self,
        action: PagerAction,
        ctx: &PagerContext<'_>,
        _index: &mut SearchIndex,
        render: &dyn CellLines,
    ) -> PagerOutcome {
        self.settle(ctx, render);
        let outcome = self.act(action, ctx, render);
        self.remember(ctx);
        outcome
    }

    fn act(
        &mut self,
        action: PagerAction,
        ctx: &PagerContext<'_>,
        render: &dyn CellLines,
    ) -> PagerOutcome {
        if self.typing.is_some() {
            return match action {
                PagerAction::Close => PagerOutcome::Close,
                PagerAction::Escape => {
                    self.cancel_typing();
                    PagerOutcome::Stay { redraw: true }
                }
                _ => PagerOutcome::Stay { redraw: false },
            };
        }
        match action {
            PagerAction::Close => PagerOutcome::Close,
            PagerAction::Copy => PagerOutcome::Copy {
                index: self.cell_index,
            },
            PagerAction::Escape => {
                if self.confirmed.is_some() {
                    self.confirmed = None;
                    self.matches.clear();
                    self.current = None;
                    PagerOutcome::Stay { redraw: true }
                } else {
                    PagerOutcome::Close
                }
            }
            PagerAction::LineUp => self.scroll_up(ctx, 1, render),
            PagerAction::LineDown => self.scroll_down(ctx, 1, render),
            PagerAction::PageUp => self.scroll_up(ctx, self.page_size(ctx), render),
            PagerAction::PageDown => self.scroll_down(ctx, self.page_size(ctx), render),
            PagerAction::HalfPageUp => self.scroll_up(ctx, self.half_page_size(ctx), render),
            PagerAction::HalfPageDown => self.scroll_down(ctx, self.half_page_size(ctx), render),
            PagerAction::Top => {
                self.locate_match = false;
                if (self.cell_index, self.line_in_cell) == (0, 0) && ctx.can_load_older() {
                    self.follow = false;
                    self.wants_older = true;
                    return PagerOutcome::Stay { redraw: true };
                }
                self.cell_index = 0;
                self.line_in_cell = 0;
                self.follow = self.document_fits(ctx, render);
                PagerOutcome::Stay { redraw: true }
            }
            PagerAction::Bottom => {
                self.locate_match = false;
                self.snap_to_bottom(ctx, render);
                self.follow = true;
                self.new_output = false;
                PagerOutcome::Stay { redraw: true }
            }
            PagerAction::PrevPrompt => self.jump_to_prompt(ctx, false),
            PagerAction::NextPrompt => self.jump_to_prompt(ctx, true),
            PagerAction::StartSearch => {
                self.start_typing();
                PagerOutcome::Stay { redraw: true }
            }
            PagerAction::NextMatch => self.step_match(ctx, true),
            PagerAction::PrevMatch => self.step_match(ctx, false),
            PagerAction::ToggleDetails => {
                self.details = match self.details {
                    Details::Expanded => Details::Compact,
                    Details::Compact => Details::Expanded,
                };
                self.doc.clear();
                PagerOutcome::Stay { redraw: true }
            }
        }
    }

    /// Apply one search-prompt edit.
    pub fn handle_search_input(
        &mut self,
        input: SearchInput,
        ctx: &PagerContext<'_>,
        index: &mut SearchIndex,
    ) -> PagerOutcome {
        self.follow_older(ctx);
        let outcome = self.edit_search(input, ctx, index);
        self.remember(ctx);
        outcome
    }

    fn edit_search(
        &mut self,
        input: SearchInput,
        ctx: &PagerContext<'_>,
        index: &mut SearchIndex,
    ) -> PagerOutcome {
        match input {
            SearchInput::Char(character) => {
                self.start_typing();
                if let Some(typing) = self.typing.as_mut()
                    && typing.query.chars().count() < QUERY_LIMIT
                {
                    typing.query.push(character);
                }
                self.search_from_anchor(ctx, index);
                PagerOutcome::Stay { redraw: true }
            }
            SearchInput::Paste(text) => {
                self.start_typing();
                let first = text.split('\n').next().unwrap_or("").to_string();
                if let Some(typing) = self.typing.as_mut() {
                    for character in first.chars() {
                        if typing.query.chars().count() >= QUERY_LIMIT {
                            break;
                        }
                        typing.query.push(character);
                    }
                }
                self.search_from_anchor(ctx, index);
                PagerOutcome::Stay { redraw: true }
            }
            SearchInput::Backspace => {
                let Some(typing) = self.typing.as_mut() else {
                    return PagerOutcome::Stay { redraw: false };
                };
                if typing.query.is_empty() {
                    self.cancel_typing();
                    return PagerOutcome::Stay { redraw: true };
                }
                typing.query.pop();
                self.search_from_anchor(ctx, index);
                PagerOutcome::Stay { redraw: true }
            }
            SearchInput::Enter => {
                let Some(typing) = self.typing.as_ref() else {
                    return PagerOutcome::Stay { redraw: false };
                };
                if typing.query.is_empty() {
                    match self.last_confirmed.clone() {
                        Some(query) => {
                            if let Some(typing) = self.typing.as_mut() {
                                typing.query = query.text.clone();
                            }
                            self.search_from_anchor(ctx, index);
                            self.confirm_search(ctx, index);
                        }
                        None => {
                            self.cancel_typing();
                        }
                    }
                } else {
                    self.search_from_anchor(ctx, index);
                    self.confirm_search(ctx, index);
                }
                PagerOutcome::Stay { redraw: true }
            }
            SearchInput::Escape => {
                if self.typing.is_some() {
                    self.cancel_typing();
                    PagerOutcome::Stay { redraw: true }
                } else {
                    PagerOutcome::Stay { redraw: false }
                }
            }
        }
    }

    /// Show `sentence` in the footer until the next search.
    pub fn show_notice(&mut self, sentence: &str) {
        self.notice = Some(sentence.to_owned());
    }

    /// Whether the last key went up where older history is missing. The view stays where it is,
    /// and the application may ask Hermes.
    pub fn take_older_wish(&mut self) -> bool {
        std::mem::take(&mut self.wants_older)
    }

    /// A search query is being typed.
    #[must_use]
    pub fn is_typing_search(&self) -> bool {
        self.typing.is_some()
    }

    /// The session's cells changed.
    pub fn content_changed(&mut self, ctx: &PagerContext<'_>, index: &mut SearchIndex) {
        let extent = ctx.output_extent();
        if ctx.source_epoch != self.epoch {
            self.epoch = ctx.source_epoch;
            self.new_output = false;
            self.doc.clear();
            self.find_message_again(ctx);
            self.notice = Some("transcript reloaded from Hermes".to_string());
        } else {
            self.follow_older(ctx);
            self.new_output |= !self.follow && extent != self.observed_extent;
        }
        self.observed_extent = extent;
        self.rerun_search(ctx, index);
    }

    /// The terminal size changed. The top cell stays.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        if self.cols != cols {
            self.cols = cols;
            self.doc.clear();
        }
        self.rows = rows;
    }

    /// Forget rendered cells after the application changes the renderer's theme or options.
    pub fn invalidate_rendering(&mut self) {
        self.doc.clear();
    }

    /// Expanded or compact. The application builds the renderer from this on every draw.
    #[must_use]
    pub fn details(&self) -> Details {
        self.details
    }

    /// Draw into the overlay buffer.
    pub fn draw(
        &mut self,
        area: Rect,
        buf: &mut Buffer,
        ctx: &PagerContext<'_>,
        render: &dyn CellLines,
    ) {
        self.draw_with_theme(area, buf, ctx, render, &ViewStyles::default());
    }

    /// Draw the pager with an explicit palette shared by movement and rendering.
    pub fn draw_with_theme(
        &mut self,
        area: Rect,
        buf: &mut Buffer,
        ctx: &PagerContext<'_>,
        render: &dyn CellLines,
        views: &ViewStyles,
    ) {
        if self.views != *views {
            self.doc.clear();
            self.views = views.clone();
        }
        let theme = views.pager_theme();
        // The overlay always draws at the newest size, so the pager takes that size.
        self.resize(area.width, area.height);
        let cols = area.width;
        let banners = self.banners(ctx);
        let right_raw = self.right_part(ctx);
        let right = sanitize(&right_raw);
        let right_width = right.width();
        let reserved = 1 + u16::try_from(banners.len()).unwrap_or(u16::MAX);
        let max_footer_rows = usize::from(area.height.saturating_sub(reserved + 2)).max(1);
        let wrapped_notice =
            self.wrapped_notice_lines(usize::from(cols), right_width, max_footer_rows);
        let footer_rows =
            u16::try_from(wrapped_notice.as_ref().map_or(1, |(lines, share_last)| {
                if *share_last {
                    lines.len()
                } else {
                    lines.len() + 1
                }
            }))
            .unwrap_or(1);
        let body = area.height.saturating_sub(reserved + footer_rows);
        if cols < 20 || body < 2 {
            let text = fit(TOO_SMALL, usize::from(cols));
            buf.set_stringn(area.x, area.y, text, usize::from(cols), theme.header);
            views.finish(area, buf, t::TRANSCRIPT_BACKGROUND, true);
            return;
        }

        self.settle(ctx, render);
        // A following view sits at the end of the session, whatever size the screen is now.
        if self.follow {
            let own = self.internal_render(render);
            let layout = |index| ctx.layout(index, cols, &self.views);
            let (cell, line) =
                self.doc
                    .rendered_bottom_snap(ctx.all(), body, layout, self.details, render, &own);
            self.cell_index = cell;
            self.line_in_cell = line;
        } else if self.locate_match {
            self.locate_rendered_match(ctx, render, usize::from(body));
        }
        if let Some(cell) = ctx.all().get(self.cell_index) {
            let own = self.internal_render(render);
            let len = self
                .doc
                .cell_lines(
                    cell,
                    self.cell_index,
                    ctx.layout(self.cell_index, cols, &self.views),
                    self.details,
                    render,
                    &own,
                )
                .len();
            self.line_in_cell = self.line_in_cell.min(len.saturating_sub(1));
        }
        self.draw_header(area, buf, ctx, &theme);
        let mut row = area.y + 1;
        for banner in &banners {
            let text = fit(banner, usize::from(cols));
            buf.set_stringn(area.x, row, text, usize::from(cols), theme.banner);
            row += 1;
        }
        let body_area = Rect {
            x: area.x,
            y: row,
            width: area.width,
            height: body,
        };
        let footer_area = Rect {
            x: area.x,
            y: area.y + area.height.saturating_sub(footer_rows),
            width: area.width,
            height: footer_rows,
        };
        self.draw_body(body_area, buf, ctx, render, &theme);
        self.draw_footer(
            footer_area,
            buf,
            right.as_ref(),
            wrapped_notice.as_ref(),
            ctx.is_older_missing(),
            &theme,
        );
        views.finish(area, buf, t::TRANSCRIPT_BACKGROUND, true);
        self.remember(ctx);
    }

    /// The header row: the title on the left, the state on the right.
    fn draw_header(
        &self,
        area: Rect,
        buf: &mut Buffer,
        ctx: &PagerContext<'_>,
        theme: &PagerTheme,
    ) {
        let row = Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: 1,
        };
        buf.set_style(row, theme.header);
        let right = if ctx.running { "working" } else { "idle" };
        let right_width = right.width();
        let avail = usize::from(area.width).saturating_sub(right_width + 1);
        let sanitized_title = sanitize(ctx.title);
        let title = if sanitized_title.is_empty() {
            "untitled session"
        } else {
            sanitized_title.as_ref()
        };
        let count = format!(" · {} cells", ctx.all().len());
        let head = " Transcript · ";
        let mut left = format!("{head}{title}{count}");
        if let Some(date) = self
            .day_at_top(ctx)
            .map(|day| format!(" · {}", day_text(day)))
        {
            // The footer counts the cells too, so the count gives way to the date.
            let count = if left.width() + date.width() <= avail {
                count.as_str()
            } else {
                ""
            };
            let room = avail.saturating_sub(head.width() + count.width() + date.width());
            if room >= title.width().min(DATED_TITLE) {
                left = format!("{head}{}{count}{date}", fit(title, room));
            }
        }
        if left.width() > avail {
            let room = avail.saturating_sub(head.width());
            left = format!("{}{}{}", head, fit(title, room), count);
            if left.width() > avail {
                left = format!("{}{}", head, fit(title, avail.saturating_sub(head.width())));
            }
        }
        buf.set_stringn(area.x, area.y, fit(&left, avail), avail, theme.header);
        let right_x = area.x
            + area
                .width
                .saturating_sub(u16::try_from(right_width).unwrap_or(0));
        buf.set_stringn(right_x, area.y, right, right_width, theme.header);
    }

    /// The day of the message at the top, unless its date is in view.
    fn day_at_top(&self, ctx: &PagerContext<'_>) -> Option<i64> {
        let said = ctx.said()?;
        let cells = ctx.all();
        if cells.len() > self.cell_index
            && ctx
                .layout(self.cell_index, self.cols, &self.views)
                .shows_date_from(self.line_in_cell)
        {
            return None;
        }
        said.day_before(&cells, self.cell_index + 1)
    }

    /// The body: the cells from the anchor down.
    fn draw_body(
        &mut self,
        area: Rect,
        buf: &mut Buffer,
        ctx: &PagerContext<'_>,
        render: &dyn CellLines,
        theme: &PagerTheme,
    ) {
        let query = self.active_query();
        let current = self
            .current
            .and_then(|index| self.matches.get(index))
            .copied();
        let matches = &self.matches;
        let time_style = self.views.inline(t::TRANSCRIPT_TIMESTAMP, theme.dim);
        let hole_text = ctx.hole_text();
        let all = ctx.all();
        let entries = all.iter_from(self.cell_index).map(TranscriptEntry::Cell);
        let mut cached: Option<CachedCellHits> = None;
        render::draw_rows(
            &mut self.doc,
            entries,
            area,
            buf,
            render,
            render::BodyPosition {
                details: self.details,
                anchor: (self.cell_index, self.line_in_cell),
            },
            &self.views,
            |index| ctx.layout(index, area.width, &self.views),
            |cell, line, lines| {
                let layout = match &cached {
                    Some(paint) if paint.cell == cell => paint.layout,
                    _ => ctx.layout(cell, area.width, &self.views),
                };
                if layout.is_hole(line) {
                    let text = fit(&hole_text, usize::from(area.width));
                    return PaintedRow {
                        line: Line::styled(text, theme.banner),
                        gutter: None,
                        beside: None,
                    };
                }
                if let Some(date) = layout.date_line(line, area.width, time_style) {
                    return PaintedRow {
                        line: date,
                        gutter: None,
                        beside: None,
                    };
                }
                let refresh = cached.as_ref().is_none_or(|paint| paint.cell != cell);
                if refresh {
                    let mut occurrence = None;
                    let mut gutter = false;
                    let first = matches.partition_point(|item| item.cell_index < cell);
                    let last = matches.partition_point(|item| item.cell_index <= cell);
                    let user_hits = match all.get(cell) {
                        Some(Cell::User(user)) if query.is_some() => user_match_positions(
                            user.transcript_text(),
                            lines,
                            &matches[first..last],
                        ),
                        _ => None,
                    };
                    if let Some(found) = current.filter(|found| found.cell_index == cell) {
                        if let Some(positions) = &user_hits {
                            gutter = positions
                                .first_rows
                                .get(found.ordinal_in_cell)
                                .copied()
                                .flatten()
                                .is_none();
                        } else {
                            let hits = rendered_hits(lines, query.as_ref());
                            if hits.total == last - first && found.ordinal_in_cell < hits.total {
                                let mut left = found.ordinal_in_cell;
                                for (row, occurrences) in hits.per_line.iter().enumerate() {
                                    if left < occurrences.len() {
                                        occurrence = Some((row, occurrences[left].0));
                                        break;
                                    }
                                    left -= occurrences.len();
                                }
                            } else {
                                gutter = true;
                            }
                        }
                    }
                    cached = Some(CachedCellHits {
                        cell,
                        layout,
                        occurrence,
                        gutter,
                        user_hits,
                    });
                }
                // The cache is assigned immediately above for each new cell.
                let paint = cached.as_ref().expect("the cell was just cached");
                let current_offset = paint
                    .occurrence
                    .filter(|(row, _)| *row == line)
                    .map(|(_, column)| column);
                let painted = match (&query, &paint.user_hits) {
                    (Some(_), Some(positions)) => {
                        let ordinal = current
                            .filter(|found| found.cell_index == cell)
                            .map(|found| found.ordinal_in_cell);
                        let fragments = positions.rows[line]
                            .iter()
                            .map(|&(start, length, hit)| (start, length, ordinal == Some(hit)))
                            .collect::<Vec<_>>();
                        search::highlight_fragments(&lines[line], &fragments, theme)
                    }
                    (Some(query), None) => {
                        highlight_line(&lines[line], query, current_offset, theme)
                    }
                    (None, _) => lines[line].clone(),
                };
                let is_marked = paint.gutter && line == layout.mark_row();
                PaintedRow {
                    line: painted,
                    gutter: is_marked.then_some(theme.gutter_mark),
                    beside: ctx
                        .times
                        .and_then(|times| layout.clock(line, times.zone))
                        .map(|clock| (clock, time_style)),
                }
            },
        );
    }

    /// Wrap a footer notice across rows when it does not fit beside the right status.
    ///
    /// Returns `Some((lines, share_last))` only when wrapping is needed. When `share_last` is
    /// `true`, the final wrapped line shares the bottom row with the right-hand position text;
    /// otherwise the right-hand text sits on an extra bottom row below the wrapped lines.
    fn wrapped_notice_lines(
        &self,
        width: usize,
        right_width: usize,
        max_rows: usize,
    ) -> Option<(Vec<String>, bool)> {
        let notice = self.notice.as_deref()?;
        let clean = sanitize(notice);
        let avail = width.saturating_sub(right_width + 1);
        if clean.width() <= avail || max_rows <= 1 || width < 2 {
            return None;
        }
        let mut lines = wrap_words(clean.as_ref(), width);
        if lines.is_empty() {
            return None;
        }
        if lines.len() > max_rows {
            let tail = lines.split_off(max_rows - 1).join(" ");
            lines.push(fit(&tail, avail.max(1)));
            return Some((lines, true));
        }
        let last_fits_beside_right = lines.last().is_some_and(|line| line.width() <= avail);
        if last_fits_beside_right {
            Some((lines, true))
        } else if lines.len() < max_rows {
            Some((lines, false))
        } else {
            if let Some(last) = lines.last_mut() {
                *last = fit(last, avail.max(1));
            }
            Some((lines, true))
        }
    }

    /// The footer row(s): wrapped notice rows when needed, hints on the left, position on the right.
    fn draw_footer(
        &self,
        footer: Rect,
        buf: &mut Buffer,
        right: &str,
        wrapped_notice: Option<&(Vec<String>, bool)>,
        is_older_missing: bool,
        theme: &PagerTheme,
    ) {
        for y in footer.y..footer.y + footer.height {
            for x in footer.x..footer.x + footer.width {
                buf[(x, y)].reset();
            }
        }
        buf.set_style(footer, theme.footer);
        let row = footer.y + footer.height.saturating_sub(1);
        let right_width = right.width();
        let avail = usize::from(footer.width).saturating_sub(right_width + 1);
        if let Some((lines, share_last)) = wrapped_notice {
            let upper = if *share_last {
                lines.len().saturating_sub(1)
            } else {
                lines.len()
            };
            for (offset, line) in lines.iter().take(upper).enumerate() {
                let y = footer.y + u16::try_from(offset).unwrap_or(0);
                buf.set_stringn(footer.x, y, line, usize::from(footer.width), theme.footer);
            }
            if *share_last
                && let Some(last) = lines.last()
                && avail >= 2
            {
                buf.set_stringn(footer.x, row, fit(last, avail), avail, theme.footer);
            }
        } else {
            let left_raw = self.left_part(avail, is_older_missing);
            let left_clean = sanitize(&left_raw);
            let left = if avail < 2 {
                String::new()
            } else {
                fit(&left_clean, avail)
            };
            buf.set_stringn(footer.x, row, left, avail, theme.footer);
        }
        if right_width <= usize::from(footer.width) {
            let right_cols = u16::try_from(right_width).unwrap_or(footer.width);
            let x = footer
                .x
                .saturating_add(footer.width.saturating_sub(right_cols.min(footer.width)));
            buf.set_stringn(
                x,
                row,
                right,
                right_width.min(usize::from(footer.right().saturating_sub(x))),
                theme.footer,
            );
        } else {
            buf.set_stringn(
                footer.x,
                row,
                fit(right, usize::from(footer.width)),
                usize::from(footer.width),
                theme.footer,
            );
        }
    }

    /// The banners, in the order they are shown.
    fn banners(&self, ctx: &PagerContext<'_>) -> Vec<Cow<'static, str>> {
        let mut out: Vec<Cow<'static, str>> = Vec::new();
        if ctx.needs_answer {
            out.push(WAITING_BANNER.into());
        }
        match ctx.connection {
            ConnectionBanner::Connected => {}
            ConnectionBanner::Reconnecting => out.push(RECONNECTING_BANNER.into()),
            ConnectionBanner::Disconnected => out.push(DISCONNECTED_BANNER.into()),
        }
        if ctx.is_cut_for_good() {
            out.push(TRUNCATED_BANNER.into());
        }
        out.extend(ctx.older_banner().map(Cow::from));
        out
    }

    /// The left part of the footer.
    fn left_part(&self, available: usize, is_older_missing: bool) -> String {
        if let Some(notice) = &self.notice {
            return notice.clone();
        }
        if let Some(typing) = &self.typing {
            return format!("/{}\u{258f}", typing.query);
        }
        if let Some(query) = &self.confirmed {
            let mut count = if self.matches.is_empty() {
                "no match".to_owned()
            } else {
                format!(
                    "{} of {}",
                    self.current.map_or(0, |index| index + 1),
                    self.matches.len()
                )
            };
            if is_older_missing {
                count.push_str(OLDER_NOT_SEARCHED);
            }
            let hints = if !self.matches.is_empty() && available >= count.width() + 32 {
                " · n next · N prev · Esc clears"
            } else if !self.matches.is_empty() && available >= count.width() + 23 {
                " · n/N hits · Esc clears"
            } else {
                " · Esc clears"
            };
            let room = available.saturating_sub(count.width() + hints.width() + 3);
            return if room >= 2 {
                format!("\"{}\" {count}{hints}", fit(&query.text, room))
            } else if count.width() + hints.width() <= available {
                format!("{count}{hints}")
            } else {
                count
            };
        }
        [FULL_HINT, SHORT_HINT, "/ search · q close", "q close"]
            .into_iter()
            .find(|hint| hint.width() <= available)
            .unwrap_or_default()
            .to_owned()
    }

    /// The right part of the footer.
    fn right_part(&self, ctx: &PagerContext<'_>) -> String {
        if self.typing.is_some() {
            if self.active_query().is_none() {
                return String::new();
            }
            let mut found = if self.matches.is_empty() {
                "no match".to_string()
            } else {
                format!(
                    "{} of {}",
                    self.current.map_or(0, |index| index + 1),
                    self.matches.len()
                )
            };
            if ctx.is_older_missing() {
                found.push_str(OLDER_NOT_SEARCHED);
            }
            return found;
        }
        if ctx.all().is_empty() {
            return "cell 0/0".to_string();
        }
        if self.confirmed.is_some() && self.cols < 80 {
            return if self.new_output {
                "↓ new · End".to_owned()
            } else {
                String::new()
            };
        }
        let mut text = format!("cell {}/{}", self.cell_index + 1, ctx.all().len());
        if self.follow {
            text.push_str(" · following");
        } else if self.new_output {
            text.push_str(" · ↓ new output · End");
        }
        text
    }

    /// The query the screen shows: the one being typed, or the confirmed one.
    fn active_query(&self) -> Option<Query> {
        if let Some(typing) = &self.typing {
            if typing.query.is_empty() {
                return None;
            }
            return Some(Query::new(&typing.query));
        }
        self.confirmed.clone()
    }

    /// Open the search prompt, remembering where the view was.
    fn start_typing(&mut self) {
        if self.typing.is_some() {
            return;
        }
        self.typing = Some(Typing {
            query: String::new(),
            anchor: (self.cell_index, self.line_in_cell),
            follow: self.follow,
            confirmed: self.confirmed.clone(),
            matches: self.matches.clone(),
            current: self.current,
            locate_match: self.locate_match,
        });
        self.notice = None;
    }

    /// Close the search prompt and put the view and the search back as they were.
    fn cancel_typing(&mut self) {
        let Some(typing) = self.typing.take() else {
            return;
        };
        self.cell_index = typing.anchor.0;
        self.line_in_cell = typing.anchor.1;
        self.follow = typing.follow;
        self.confirmed = typing.confirmed;
        self.matches = typing.matches;
        self.current = typing.current;
        self.locate_match = typing.locate_match;
    }

    /// Confirm the query being typed.
    fn confirm_search(&mut self, ctx: &PagerContext<'_>, index: &mut SearchIndex) {
        let Some(typing) = self.typing.as_mut() else {
            return;
        };
        if typing.query.is_empty() {
            return;
        }
        let query = Query::new(&typing.query);
        self.typing = None;
        self.confirmed = Some(query.clone());
        self.last_confirmed = Some(query);
        self.notice = None;
        self.rerun_search(ctx, index);
    }

    /// Run the search again, keeping the current match when it is still there.
    fn rerun_search(&mut self, ctx: &PagerContext<'_>, index: &mut SearchIndex) {
        let keep = self
            .current
            .and_then(|position| self.matches.get(position))
            .map(|found| (found.cell_index, found.ordinal_in_cell));
        let Some(query) = self.active_query() else {
            self.matches.clear();
            self.current = None;
            return;
        };
        self.matches = search::find_in(ctx.all(), ctx.source_epoch, index, &query, &PLAIN);
        self.current = None;
        if self.matches.is_empty() {
            return;
        }
        if let Some((cell, ordinal)) = keep {
            let same = self
                .matches
                .iter()
                .position(|item| (item.cell_index, item.ordinal_in_cell) == (cell, ordinal));
            let next = self
                .matches
                .iter()
                .position(|item| (item.cell_index, item.ordinal_in_cell) > (cell, ordinal));
            self.current = same.or(next).or(Some(self.matches.len() - 1));
        } else {
            self.current = Some(0);
        }
    }

    /// Run the search from the cell the prompt remembered, and move to the first match there.
    fn search_from_anchor(&mut self, ctx: &PagerContext<'_>, index: &mut SearchIndex) {
        let from = self
            .typing
            .as_ref()
            .map_or(self.cell_index, |typing| typing.anchor.0);
        self.rerun_search(ctx, index);
        if self.matches.is_empty() {
            self.current = None;
            return;
        }
        let position = self
            .matches
            .iter()
            .position(|item| item.cell_index >= from)
            .unwrap_or(0);
        self.current = Some(position);
        self.go_to_match(position, ctx);
    }

    /// Move the view to a match.
    fn go_to_match(&mut self, position: usize, ctx: &PagerContext<'_>) {
        let Some(found) = self.matches.get(position).copied() else {
            return;
        };
        if self.cell_index != found.cell_index {
            self.cell_index = found.cell_index;
            self.line_in_cell = 0;
        }
        self.locate_match = true;
        self.follow = false;
        let _ = ctx;
    }

    /// Find the selected raw occurrence in the lines that are actually drawn.
    fn locate_rendered_match(
        &mut self,
        ctx: &PagerContext<'_>,
        render: &dyn CellLines,
        height: usize,
    ) {
        let Some(found) = self
            .current
            .and_then(|index| self.matches.get(index))
            .copied()
        else {
            return;
        };
        let Some(cell) = ctx.all().get(found.cell_index) else {
            return;
        };
        let own = self.internal_render(render);
        let query = self.active_query();
        let lines = self.doc.cell_lines(
            cell,
            found.cell_index,
            ctx.layout(found.cell_index, self.cols, &self.views),
            self.details,
            render,
            &own,
        );
        let first = self
            .matches
            .partition_point(|item| item.cell_index < found.cell_index);
        let last = self
            .matches
            .partition_point(|item| item.cell_index <= found.cell_index);
        let user_hits = match cell {
            Cell::User(user) => {
                user_match_positions(user.transcript_text(), &lines, &self.matches[first..last])
            }
            _ => None,
        };
        let hits = rendered_hits(&lines, query.as_ref());
        let in_cell = last - first;
        let mut ordinal = found.ordinal_in_cell;
        let mut target = 0;
        if let Some(positions) = user_hits {
            target = positions
                .first_rows
                .get(found.ordinal_in_cell)
                .copied()
                .flatten()
                .unwrap_or(0);
        } else if hits.total == in_cell {
            for (row, occurrences) in hits.per_line.iter().enumerate() {
                if ordinal < occurrences.len() {
                    target = row;
                    break;
                }
                ordinal -= occurrences.len();
            }
        }
        if self.cell_index != found.cell_index
            || target < self.line_in_cell
            || target >= self.line_in_cell.saturating_add(height)
        {
            self.cell_index = found.cell_index;
            self.line_in_cell = target;
        }
    }

    /// Move to the next or the previous match.
    fn step_match(&mut self, ctx: &PagerContext<'_>, forward: bool) -> PagerOutcome {
        let Some(query) = self.confirmed.clone() else {
            return PagerOutcome::Stay { redraw: false };
        };
        if self.matches.is_empty() {
            self.notice = Some(format!("no match for \"{}\"", query.text));
            return PagerOutcome::Stay { redraw: true };
        }
        let current = self.current.unwrap_or(0);
        let next = if forward {
            if current + 1 >= self.matches.len() {
                self.notice = Some("search wrapped to the top".to_string());
                0
            } else {
                current + 1
            }
        } else if current == 0 {
            self.notice = Some("search wrapped to the bottom".to_string());
            self.matches.len() - 1
        } else {
            current - 1
        };
        self.current = Some(next);
        self.go_to_match(next, ctx);
        PagerOutcome::Stay { redraw: true }
    }

    /// Move to the previous or the next message the person sent.
    fn jump_to_prompt(&mut self, ctx: &PagerContext<'_>, forward: bool) -> PagerOutcome {
        self.locate_match = false;
        let cells = ctx.all();
        let is_prompt = |index: &usize| matches!(cells.get(*index), Some(Cell::User(_)));
        let target = if forward {
            (self.cell_index + 1..cells.len()).find(is_prompt)
        } else if self.line_in_cell > 0 && is_prompt(&self.cell_index) {
            Some(self.cell_index)
        } else {
            (0..self.cell_index).rev().find(is_prompt)
        };
        match target {
            Some(index) => {
                self.cell_index = index;
                self.line_in_cell = 0;
                self.follow = false;
                PagerOutcome::Stay { redraw: true }
            }
            None => {
                self.notice = Some(if forward {
                    "no later prompt".to_string()
                } else if ctx.is_older_missing() {
                    "no earlier prompt is loaded".to_string()
                } else {
                    "no earlier prompt".to_string()
                });
                PagerOutcome::Stay { redraw: true }
            }
        }
    }

    /// Move the view up by a number of lines.
    fn scroll_up(
        &mut self,
        ctx: &PagerContext<'_>,
        lines: usize,
        render: &dyn CellLines,
    ) -> PagerOutcome {
        self.locate_match = false;
        let top = (self.cell_index, self.line_in_cell);
        let mut anchor = self.anchor_up(ctx, lines, render);
        // The step ends where history is missing, so that nobody passes the place unseen.
        if let Some(hole) = ctx.hole().filter(|_| ctx.can_load_older())
            && anchor < (hole, 0)
            && top >= (hole, 0)
        {
            anchor = (hole, 0);
        }
        let (cell, line) = anchor;
        let moved = (cell, line) != (self.cell_index, self.line_in_cell);
        let was_following = self.follow;
        self.cell_index = cell;
        self.line_in_cell = line;
        self.follow = false;
        self.wants_older = !moved && ctx.can_load_older();
        PagerOutcome::Stay {
            redraw: moved || was_following,
        }
    }

    /// Move the view down by a number of lines.
    fn scroll_down(
        &mut self,
        ctx: &PagerContext<'_>,
        lines: usize,
        render: &dyn CellLines,
    ) -> PagerOutcome {
        self.locate_match = false;
        let (cell, line) = self.anchor_down(ctx, lines, render);
        let moved = (cell, line) != (self.cell_index, self.line_in_cell);
        self.cell_index = cell;
        self.line_in_cell = line;
        if self.follow {
            return PagerOutcome::Stay { redraw: moved };
        }
        let bottom = self.bottom_snap(ctx, render);
        if (cell, line) == bottom {
            self.follow = true;
            self.new_output = false;
        }
        PagerOutcome::Stay { redraw: moved }
    }

    /// The anchor a number of lines up.
    fn anchor_up(
        &mut self,
        ctx: &PagerContext<'_>,
        lines: usize,
        render: &dyn CellLines,
    ) -> (usize, usize) {
        let mut cell = self.cell_index;
        let mut line = self.line_in_cell;
        let mut left = lines;
        while left > 0 {
            if line == 0 {
                if cell == 0 {
                    break;
                }
                cell -= 1;
                line = self.cell_len(ctx, cell, render);
                if line == 0 {
                    continue;
                }
            }
            line -= 1;
            left -= 1;
        }
        (cell, line)
    }

    /// The anchor a number of lines down.
    fn anchor_down(
        &mut self,
        ctx: &PagerContext<'_>,
        lines: usize,
        render: &dyn CellLines,
    ) -> (usize, usize) {
        let mut cell = self.cell_index;
        let mut line = self.line_in_cell;
        let mut left = lines;
        while left > 0 {
            let length = self.cell_len(ctx, cell, render);
            if line + 1 < length {
                line += 1;
            } else if cell + 1 < ctx.all().len() {
                cell += 1;
                line = 0;
            } else {
                break;
            }
            left -= 1;
        }
        (cell, line)
    }

    /// How many lines the cell at an index has.
    fn cell_len(&mut self, ctx: &PagerContext<'_>, cell: usize, render: &dyn CellLines) -> usize {
        let Some(current) = ctx.all().get(cell) else {
            return 0;
        };
        let own = self.internal_render(render);
        self.doc
            .cell_lines(
                current,
                cell,
                ctx.layout(cell, self.cols, &self.views),
                self.details,
                render,
                &own,
            )
            .len()
    }

    /// The anchor that shows the end of the session.
    fn bottom_snap(&mut self, ctx: &PagerContext<'_>, render: &dyn CellLines) -> (usize, usize) {
        let height = self.body_height(ctx);
        let own = self.internal_render(render);
        let layout = |index| ctx.layout(index, self.cols, &self.views);
        self.doc
            .rendered_bottom_snap(ctx.all(), height, layout, self.details, render, &own)
    }

    /// Move the view to the end of the session.
    fn snap_to_bottom(&mut self, ctx: &PagerContext<'_>, render: &dyn CellLines) {
        let (cell, line) = self.bottom_snap(ctx, render);
        self.cell_index = cell;
        self.line_in_cell = line;
    }

    /// Whether the whole session fits in the body.
    fn document_fits(&mut self, ctx: &PagerContext<'_>, render: &dyn CellLines) -> bool {
        let height = self.body_height(ctx);
        let own = self.internal_render(render);
        let layout = |index| ctx.layout(index, self.cols, &self.views);
        self.doc
            .rendered_bottom_snap(ctx.all(), height, layout, self.details, render, &own)
            == (0, 0)
    }

    /// How many rows the body has.
    fn body_height(&self, ctx: &PagerContext<'_>) -> u16 {
        let banners = u16::try_from(self.banners(ctx).len()).unwrap_or(u16::MAX);
        self.rows.saturating_sub(2 + banners)
    }

    /// How many lines a page holds.
    fn page_size(&self, ctx: &PagerContext<'_>) -> usize {
        usize::from(self.body_height(ctx).saturating_sub(1)).max(1)
    }

    /// How many lines half a page holds.
    fn half_page_size(&self, ctx: &PagerContext<'_>) -> usize {
        usize::from(self.body_height(ctx) / 2).max(1)
    }

    /// The renderer the pager uses for the cells it draws itself.
    ///
    /// The cell kinds this screen does not know are drawn by the renderer the application
    /// passes in, which is the scrollback renderer.
    fn internal_render<'a>(&self, other: &'a dyn CellLines) -> ThemedPagerCellLines<'a> {
        ThemedPagerCellLines::new(self.details, self.cols, other, &self.views)
    }
}

/// Highlight data for one cell. The body recomputes it only when the cell changes.
struct CachedCellHits {
    cell: usize,
    layout: RowLayout,
    occurrence: Option<(usize, usize)>,
    gutter: bool,
    user_hits: Option<UserMatchPositions>,
}

/// Mapped character ranges, preserving occurrences that span rows or expand during sanitization.
struct UserMatchPositions {
    rows: Vec<Vec<(usize, usize, usize)>>,
    first_rows: Vec<Option<usize>>,
}

fn user_match_positions(
    text: &str,
    lines: &[Line<'static>],
    matches: &[Match],
) -> Option<UserMatchPositions> {
    let mut rendered = Vec::new();
    for (row, line) in lines.iter().enumerate() {
        let text = line.to_string();
        if text.is_empty() {
            continue;
        }
        if !text.starts_with("› ") && !text.starts_with("  ") {
            return None;
        }
        rendered.extend(
            text.chars()
                .enumerate()
                .skip(2)
                .map(|(column, ch)| (ch, row, column)),
        );
    }
    let raw: Vec<char> = text.chars().collect();
    let mut mapped = vec![Vec::new(); raw.len()];
    let mut rendered = rendered.into_iter();
    for (index, &ch) in raw.iter().enumerate() {
        if ch == '\n' || (ch == '\r' && raw.get(index + 1).is_none_or(|next| *next == '\n')) {
            continue;
        }
        let original = ch.to_string();
        for expected in crate::history::sanitize(&original).chars() {
            let (actual, row, column) = rendered.next()?;
            if actual != expected {
                return None;
            }
            mapped[index].push((row, column));
        }
    }
    if rendered.next().is_some() {
        return None;
    }
    let mut result = UserMatchPositions {
        rows: vec![Vec::new(); lines.len()],
        first_rows: vec![None; matches.len()],
    };
    for found in matches {
        let ordinal = found.ordinal_in_cell;
        let end = found
            .char_start
            .saturating_add(found.char_len)
            .min(mapped.len());
        for &(row, column) in mapped.get(found.char_start..end)?.iter().flatten() {
            if let Some(first) = result.first_rows.get_mut(ordinal) {
                first.get_or_insert(row);
            }
            let fragments = &mut result.rows[row];
            if let Some((start, length, hit)) = fragments.last_mut()
                && *hit == ordinal
                && *start + *length == column
            {
                *length += 1;
            } else {
                fragments.push((column, 1, ordinal));
            }
        }
    }
    Some(result)
}

/// The occurrences of the query in the rendered lines of one cell.
struct RenderedHits {
    /// How many occurrences the cell holds.
    total: usize,
    /// The occurrences of each line, as character offsets.
    per_line: Vec<Vec<(usize, usize)>>,
}

/// The occurrences of the query in the rendered lines of one cell.
fn rendered_hits(lines: &[Line<'static>], query: Option<&Query>) -> RenderedHits {
    let Some(query) = query else {
        return RenderedHits {
            total: 0,
            per_line: vec![Vec::new(); lines.len()],
        };
    };
    let mut per_line = Vec::with_capacity(lines.len());
    let mut total = 0;
    for line in lines {
        let found = search::find_in_line(line, query);
        total += found.len();
        per_line.push(found);
    }
    RenderedHits { total, per_line }
}

/// The text cut to a width, with an ellipsis when it does not fit.
///
/// Controls and line separators are stand-ins before the width is measured, so a
/// multi-cell stand-in cannot spill past `width` or into the next row.
fn fit(text: &str, width: usize) -> String {
    let clean = sanitize(text);
    let text = clean.as_ref();
    if text.width() <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for character in text.chars() {
        let columns = character.width().unwrap_or(0);
        if used + columns > width.saturating_sub(1) {
            break;
        }
        out.push(character);
        used += columns;
    }
    out.push('\u{2026}');
    out
}

/// Word-wrap sanitized text to `width` display columns, breaking a single overlong token by char.
fn wrap_words(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_width = 0;
    for word in text.split_whitespace() {
        let word_width = word.width();
        if current.is_empty() {
            if word_width <= width {
                current.push_str(word);
                current_width = word_width;
            } else {
                for ch in word.chars() {
                    let cols = ch.width().unwrap_or(0);
                    if current_width + cols > width && !current.is_empty() {
                        lines.push(std::mem::take(&mut current));
                        current_width = 0;
                    }
                    current.push(ch);
                    current_width += cols;
                }
            }
        } else if current_width + 1 + word_width <= width {
            current.push(' ');
            current.push_str(word);
            current_width += 1 + word_width;
        } else {
            lines.push(std::mem::take(&mut current));
            current_width = 0;
            if word_width <= width {
                current.push_str(word);
                current_width = word_width;
            } else {
                for ch in word.chars() {
                    let cols = ch.width().unwrap_or(0);
                    if current_width + cols > width && !current.is_empty() {
                        lines.push(std::mem::take(&mut current));
                        current_width = 0;
                    }
                    current.push(ch);
                    current_width += cols;
                }
            }
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}
