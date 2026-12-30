//! Draw the fleet overlay: a header, grouped session rows, an optional peek panel, the notice
//! line and the footer. The screen reads the view state by shared reference and writes only
//! into the buffer it is given.

mod peek;
mod rows;

use crate::theme::surfaces::{ViewStyles, tokens as t};
use std::collections::BTreeMap;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use talaria_core::directory::rows::RowKey;
use talaria_core::fleet::{ParkedAnswer, ParkedCall, RowState};
use talaria_core::fleet_view::{FleetViewState, Focus, PeekStatus};
use talaria_core::review::{LabelTone, PrLabel};
use talaria_core::session::SessionState;

use crate::keys::{Action, Key, KeyCode, KeyKind, KeyMap};
use crate::prompts::PromptStack;
use crate::put_away::{self, Foot, PutAwayKeys};

use rows::{
    Columns, body_lines, cut, cut_tail, draw_body_line, draw_text, header_text, not_listed_lines,
};

/// The narrowest overlay that draws the list.
const MIN_WIDTH: u16 = 40;
/// The shortest overlay that draws the list.
const MIN_HEIGHT: u16 = 10;
/// From this height the peek panel takes the lower half; below it the panel replaces the list.
const SPLIT_HEIGHT: u16 = 20;
/// The fewest rows the peek panel gets when the screen is split.
const MIN_PANEL_ROWS: usize = 8;
/// Shown when the overlay is too small to draw.
const TOO_SMALL: &str = "Window too small for the fleet view. Esc closes.";
/// Shown before the first snapshot.
const LOOKING: &str = "Looking for sessions\u{2026}";
/// The footer of the filter line.
const FOOTER_FILTER: &str = "type to filter \u{b7} enter keep \u{b7} esc clear";
/// The footer of the answer focus when no card hint can be read.
const BACK_TO_LIST: &str = "Esc back to list";

/// The card that actually received the keys, including manual peeks outside triage.
#[derive(PartialEq, Eq)]
pub enum FleetCard {
    Prompt(talaria_core::seat_status::SeatCardId),
    Parked {
        call: Box<ParkedCall>,
        confirmation: Option<ParkedAnswer>,
    },
    External {
        responder: String,
        tool_call_id: String,
    },
}

/// A press carried across a change of card cannot express consent for the next one.
#[derive(Default)]
pub struct FleetInputGate {
    last: Option<KeyCode>,
    carried: Option<KeyCode>,
    focused: Option<(RowKey, FleetCard)>,
    hint: bool,
}

impl FleetInputGate {
    /// A small terminal replaces the entire card with a resize instruction.
    pub fn can_show_parked(area: Rect) -> bool {
        area.width >= MIN_WIDTH && area.height >= MIN_HEIGHT
    }

    fn code(key: Key) -> KeyCode {
        // Terminals can encode Shift+C as an uppercase character.
        match key.code {
            KeyCode::Char('C') => KeyCode::Char('c'),
            code => code,
        }
    }

    /// Observe keys before any view consumes them, including releases outside the fleet.
    pub fn observe(&mut self, key: Key) {
        match key.kind {
            KeyKind::Press => {
                self.last = Some(Self::code(key));
                if self.carried != self.last {
                    self.carried = None;
                    self.hint = false;
                }
            }
            KeyKind::Release if self.last == Some(Self::code(key)) => {
                self.last = None;
                self.carried = None;
                self.hint = false;
            }
            _ => {}
        }
    }

    pub fn focus(&mut self, row: &RowKey, card: FleetCard) {
        if self
            .focused
            .as_ref()
            .is_none_or(|(old, previous)| old != row || previous != &card)
        {
            self.focused = Some((row.clone(), card));
            self.carried = self.last;
            self.hint = false;
        }
    }

    /// Re-entering even the same card must carry the key that reopened it.
    pub fn clear_focus(&mut self) {
        self.focused = None;
        self.carried = None;
        self.hint = false;
    }

    /// The external agent's current permission can change between two draws.
    pub fn shows_permission(&self, need: &talaria_core::fleet::acp::PermissionRequest) -> bool {
        matches!(&self.focused, Some((_, FleetCard::External { responder, tool_call_id }))
            if responder == &need.responder && tool_call_id == &need.tool_call_id)
    }

    fn focused_row(&self) -> Option<&RowKey> {
        self.focused.as_ref().map(|(row, _)| row)
    }

    /// Two consecutive episodes can share a row and even an agent label.
    /// Only a decision on the displayed card may reach the runner.
    pub fn blocks_parked(
        &mut self,
        key: Key,
        call: &ParkedCall,
        confirmation: Option<ParkedAnswer>,
    ) -> bool {
        if !matches!(&self.focused, Some((_, FleetCard::Parked {call: drawn, confirmation: action}))
            if drawn.as_ref() == call && *action == confirmation)
        {
            return true;
        }
        self.held_or_repeated(key)
    }

    /// Repeats never answer, even after a release or a change of selection.
    pub fn blocks_answer(&mut self, key: Key, row: &RowKey, taking_text: bool) -> bool {
        let answer = match key.code {
            KeyCode::Enter => true,
            KeyCode::Char('1'..='9') => !taking_text,
            KeyCode::Char('c' | 'C') => key.mods.ctrl,
            _ => false,
        };
        if !answer {
            return false;
        }
        self.focused_row() != Some(row) || self.held_or_repeated(key)
    }

    fn held_or_repeated(&mut self, key: Key) -> bool {
        if key.kind != KeyKind::Press {
            return true;
        }
        if self.carried == Some(Self::code(key)) {
            self.hint = true;
            return true;
        }
        false
    }

    pub fn show_hint(&self) -> bool {
        self.hint
    }
}

/// The peeked session, when the panel has one to draw.
pub struct PeekPanel<'a> {
    pub session: &'a SessionState,
    pub stack: Option<&'a PromptStack>,
    pub now: f64,
    /// Live sub-agents for this row; `None` when unknown.
    pub subagents: Option<u32>,
    /// Running processes and detached tasks; `None` when unknown.
    pub background: Option<usize>,
}

/// A transcript and permission choices owned by an external agent.
pub struct ExternalPeekPanel<'a> {
    pub mapping: &'a talaria_core::fleet::acp::AcpMapping,
    pub selected_option: usize,
    pub now: f64,
}

/// Key names for the fleet list and footer. A `None` leaves that hint out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetKeyLabels {
    /// The composer shortcut for the fleet, distinct from opening a selected row.
    pub view_open: Option<String>,
    pub open: Option<String>,
    pub open_in_pane: Option<String>,
    pub peek: Option<String>,
    pub reply: Option<String>,
    pub steer: Option<String>,
    pub stop: Option<String>,
    pub answer: Option<String>,
    pub skip: Option<String>,
    pub review: Option<String>,
    pub filter: Option<String>,
    pub put_away: PutAwayKeys,
}

impl Default for FleetKeyLabels {
    fn default() -> Self {
        let some = |text: &str| Some(text.to_owned());
        Self {
            view_open: some(crate::keys::DEFAULT_FLEET_VIEW_OPEN),
            open: some("enter"),
            open_in_pane: some("o"),
            peek: some("space"),
            reply: some("r"),
            steer: some("alt+k"),
            stop: some("x"),
            answer: some("a"),
            skip: some("pagedown"),
            review: some("v"),
            filter: some("/"),
            put_away: PutAwayKeys::default(),
        }
    }
}

impl FleetKeyLabels {
    /// The first key bound to each fleet action, in lower case.
    #[must_use]
    pub fn from_key_map(map: &KeyMap) -> Self {
        let label = |action: Action| map.label(action).map(|text| text.to_lowercase());
        Self {
            view_open: label(Action::FleetViewOpen),
            open: label(Action::FleetOpen),
            open_in_pane: label(Action::FleetOpenInPane),
            peek: label(Action::FleetPeek),
            reply: label(Action::FleetReply),
            steer: label(Action::FleetSteer),
            stop: label(Action::FleetStop),
            answer: label(Action::FleetAnswer),
            skip: label(Action::FleetPageDown),
            review: label(Action::FleetReview),
            filter: label(Action::FleetFilter),
            put_away: PutAwayKeys::of_the_fleet(map),
        }
    }
}

/// Colours for one fleet frame. Stale rows use the dim modifier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FleetTheme {
    pub needs_you: Style,
    pub working: Style,
    pub failed: Style,
    pub done: Style,
    pub idle: Style,
    pub dim: Style,
    pub header: Style,
    pub footer: Style,
    /// Added to the row under the cursor.
    pub cursor: Style,
    /// A group header such as `WORKING (3)`.
    pub group: Style,
    /// The notice line.
    pub notice: Style,
    /// A pull-request label with passing checks, or a merged pull request in `Success`.
    pub success: Style,
    /// A pull-request label with failing checks.
    pub error: Style,
    /// A pull-request label with pending checks.
    pub warning: Style,
    /// A pull-request label with no checks, a closed pull request, or a stale label.
    pub muted: Style,
    /// A merged pull request.
    pub accent: Style,
    /// Key names for the empty list and footer.
    pub keys: FleetKeyLabels,
    /// Show the release instruction in the existing message row.
    pub held_key_hint: bool,
}

impl Default for FleetTheme {
    fn default() -> Self {
        Self {
            needs_you: Style::default(),
            working: Style::default(),
            failed: Style::default(),
            done: Style::default(),
            idle: Style::default(),
            dim: Style::default().add_modifier(Modifier::DIM),
            header: Style::default().add_modifier(Modifier::BOLD),
            footer: Style::default().add_modifier(Modifier::DIM),
            cursor: Style::default().reversed(),
            group: Style::default().add_modifier(Modifier::BOLD),
            notice: Style::default(),
            success: Style::default(),
            error: Style::default(),
            warning: Style::default(),
            muted: Style::default().add_modifier(Modifier::DIM),
            accent: Style::default(),
            keys: FleetKeyLabels::default(),
            held_key_hint: false,
        }
    }
}

impl FleetTheme {
    /// The default theme with hints naming the keys bound in `map`.
    #[must_use]
    pub fn with_key_map(map: &KeyMap) -> Self {
        Self {
            keys: FleetKeyLabels::from_key_map(map),
            ..Self::default()
        }
    }

    /// The style for a row in `state`. Stale rows are dim as well as coloured.
    #[must_use]
    pub fn row_style(&self, state: RowState, stale: bool) -> Style {
        let base = match state {
            RowState::NeedsYou => self.needs_you,
            RowState::Working => self.working,
            RowState::Failed => self.failed,
            RowState::Done => self.done,
            RowState::Idle => self.idle,
        };
        if stale { base.patch(self.dim) } else { base }
    }

    /// The style for a pull-request label in `tone`.
    #[must_use]
    pub fn label_style(&self, tone: LabelTone) -> Style {
        match tone {
            LabelTone::Success => self.success,
            LabelTone::Error => self.error,
            LabelTone::Warning => self.warning,
            LabelTone::Muted => self.muted,
            LabelTone::Accent => self.accent,
        }
    }
}

/// What the peek area shows.
enum Panel<'a> {
    /// The session is being attached, or the panel has nothing yet.
    Opening,
    /// The attach failed.
    Failed(&'a str),
    /// The session's latest output.
    Session(&'a PeekPanel<'a>),
    External(&'a ExternalPeekPanel<'a>),
    /// Visible terminal output supplied by a live pane owner.
    Terminal(&'a str),
}

/// The fleet overlay.
pub struct FleetView;

impl FleetView {
    /// Draw into `buf`. Nothing outside `area` is touched.
    pub fn draw(
        state: &FleetViewState,
        peek: Option<PeekPanel<'_>>,
        area: Rect,
        buf: &mut Buffer,
        theme: &FleetTheme,
    ) {
        Self::draw_with_labels(state, peek, area, buf, theme, &BTreeMap::new());
    }

    /// Draw the fleet with resolved view styles.
    pub fn draw_with_theme(
        state: &FleetViewState,
        peek: Option<PeekPanel<'_>>,
        area: Rect,
        buf: &mut Buffer,
        theme: &FleetTheme,
        views: &ViewStyles,
    ) {
        Self::draw_with_sources_and_theme(
            state,
            peek,
            None,
            area,
            buf,
            theme,
            &BTreeMap::new(),
            views,
        );
    }

    /// Draw like `draw`, with each row's pull-request label taken from `labels`. A row without
    /// a label leaves its cell blank, and the `PR` column shows only when a visible row has one.
    pub fn draw_with_labels(
        state: &FleetViewState,
        peek: Option<PeekPanel<'_>>,
        area: Rect,
        buf: &mut Buffer,
        theme: &FleetTheme,
        labels: &BTreeMap<RowKey, PrLabel>,
    ) {
        Self::draw_with_sources(state, peek, None, area, buf, theme, labels);
    }

    /// Draw the fleet using either a Hermes or an external transcript source.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_with_sources(
        state: &FleetViewState,
        peek: Option<PeekPanel<'_>>,
        external: Option<ExternalPeekPanel<'_>>,
        area: Rect,
        buf: &mut Buffer,
        theme: &FleetTheme,
        labels: &BTreeMap<RowKey, PrLabel>,
    ) {
        Self::draw_inner(state, peek, external, area, buf, theme, labels, None);
    }

    /// Draw the fleet and transcript sources with resolved view styles.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_with_sources_and_theme(
        state: &FleetViewState,
        peek: Option<PeekPanel<'_>>,
        external: Option<ExternalPeekPanel<'_>>,
        area: Rect,
        buf: &mut Buffer,
        theme: &FleetTheme,
        labels: &BTreeMap<RowKey, PrLabel>,
        views: &ViewStyles,
    ) {
        let mut resolved = theme.clone();
        resolved.needs_you = views.style(t::FLEET_STATE_ATTENTION, theme.needs_you);
        resolved.working = views.style(t::FLEET_STATE_WORKING, theme.working);
        resolved.failed = views.style(t::FLEET_STATE_FAILED, theme.failed);
        resolved.done = views.style(t::FLEET_STATE_DONE, theme.done);
        resolved.idle = views.style(t::FLEET_STATE_IDLE, theme.idle);
        resolved.dim = views.style(t::FLEET_SECONDARY, theme.dim);
        resolved.header = views.style(t::FLEET_HEADER, theme.header);
        resolved.footer = views.style(t::FLEET_SECONDARY, theme.footer);
        resolved.cursor = views.style(t::FLEET_CURSOR, theme.cursor);
        if !views.color() {
            resolved.cursor = resolved.cursor.reversed();
        }
        resolved.group = views.style(t::FLEET_GROUP, theme.group);
        resolved.notice = views.style(t::FLEET_INPUT, theme.notice);
        resolved.success = views.style(t::FLEET_LABEL_SUCCESS, theme.success);
        resolved.error = views.style(t::FLEET_LABEL_ERROR, theme.error);
        resolved.warning = views.style(t::FLEET_LABEL_WARNING, theme.warning);
        resolved.muted = views.style(t::FLEET_LABEL_MUTED, theme.muted);
        resolved.accent = views.style(t::FLEET_LABEL_ACCENT, theme.accent);
        Self::draw_inner(
            state,
            peek,
            external,
            area,
            buf,
            &resolved,
            labels,
            Some(views),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_inner(
        state: &FleetViewState,
        peek: Option<PeekPanel<'_>>,
        external: Option<ExternalPeekPanel<'_>>,
        area: Rect,
        buf: &mut Buffer,
        theme: &FleetTheme,
        labels: &BTreeMap<RowKey, PrLabel>,
        views: Option<&ViewStyles>,
    ) {
        let area = area.intersection(buf.area);
        if area.is_empty() {
            if let Some(stack) = peek.as_ref().and_then(|panel| panel.stack) {
                stack.set_approval_confirm_blocked(true);
            }
            return;
        }
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                buf[(x, y)].reset();
            }
        }
        let panel = panel_of(state, peek.as_ref(), external.as_ref());
        if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
            if let Some(stack) = peek.as_ref().and_then(|panel| panel.stack) {
                stack.set_approval_confirm_blocked(true);
            }
            draw_too_small(area, buf, theme);
            if let Some(v) = views {
                v.finish(area, buf, t::LIST_BACKGROUND, true);
            }
            return;
        }
        let width = usize::from(area.width);
        let foot = foot(state, theme, area);
        let command = match &foot {
            None => command_rows(state, area),
            Some(_) => Vec::new(),
        };
        let notice_row = match &foot {
            Some(foot) if foot.asks() => area.bottom().saturating_sub(foot.height()),
            Some(foot) => (area.bottom() - 1).saturating_sub(foot.height()),
            None => (area.bottom() - 1)
                .saturating_sub(u16::try_from(command.len()).unwrap_or(u16::MAX).max(1)),
        };
        let footer_row = area.bottom() - 1;

        if !matches!(panel, Some(Panel::Session(_)))
            && let Some(stack) = peek.as_ref().and_then(|panel| panel.stack)
        {
            stack.set_approval_confirm_blocked(true);
        }
        let has_card = panel_has_card(state, panel.as_ref());

        if state.seen_snapshot() {
            draw_body(
                state,
                panel.as_ref(),
                area,
                buf,
                theme,
                notice_row,
                labels,
                views,
            );
        } else {
            if let Some(stack) = peek.as_ref().and_then(|panel| panel.stack) {
                stack.set_approval_confirm_blocked(true);
            }
            draw_text(buf, area.x, area.y, LOOKING, width, theme.notice);
        }
        match &foot {
            Some(foot) => foot.draw(area, buf, views, theme.notice),
            None if command.is_empty() => draw_notice(state, area, buf, theme, notice_row, views),
            None => {
                for (y, row) in (notice_row..footer_row).zip(&command) {
                    let row = crate::history::sanitize(row);
                    draw_text(buf, area.x, y, &row, width, theme.notice);
                }
            }
        }
        if foot.as_ref().is_some_and(Foot::asks) {
            if let Some(v) = views {
                v.finish(area, buf, t::LIST_BACKGROUND, true);
            }
            return;
        }
        let footer = footer_text(state, theme, has_card, panel.as_ref());
        let footer = if state.reply_says().is_some() {
            cut(&footer, width, false)
        } else {
            crate::footer::whole(&footer, area.width)
        };
        if state.reply_says().is_some() {
            draw_text(buf, area.x, footer_row, &footer, width, theme.notice);
            if let Some(v) = views {
                v.finish(area, buf, t::LIST_BACKGROUND, true);
            }
        } else if let Some(v) = views {
            let hints = crate::chrome::hints(v, &footer, t::FLEET_SECONDARY, theme.footer);
            buf.set_line(area.x, footer_row, &hints, area.width);
            v.finish(area, buf, t::LIST_BACKGROUND, true);
        } else {
            draw_text(buf, area.x, footer_row, &footer, width, theme.footer);
        }
    }
}

fn draw_too_small(area: Rect, buf: &mut Buffer, theme: &FleetTheme) {
    let width = usize::from(area.width);
    let pieces = rows::wrap_words(TOO_SMALL, width);
    for (y, piece) in (area.y..area.bottom()).zip(&pieces) {
        draw_text(buf, area.x, y, piece, width, theme.notice);
    }
}

/// Which panel to draw: the failure or opening text from the view state first, otherwise the
/// session passed in.
fn panel_of<'a>(
    state: &'a FleetViewState,
    peek: Option<&'a PeekPanel<'a>>,
    external: Option<&'a ExternalPeekPanel<'a>>,
) -> Option<Panel<'a>> {
    match (state.peek(), peek, external) {
        (Some((_, PeekStatus::Opening)), _, _) => Some(Panel::Opening),
        (Some((_, PeekStatus::Failed { text })), _, _) => Some(Panel::Failed(text)),
        (_, _, Some(panel)) => Some(Panel::External(panel)),
        (_, Some(panel), _) => Some(Panel::Session(panel)),
        (Some((_, PeekStatus::Open { .. })), None, None) if state.external_peek().is_some() => {
            state.external_peek().map(Panel::Terminal)
        }
        (Some((_, PeekStatus::Open { .. })), None, None) => Some(Panel::Opening),
        (None, None, None) => None,
    }
}

/// Whether the peek shows an open card, which adds `a answer` to the footer.
fn panel_has_card(state: &FleetViewState, panel: Option<&Panel<'_>>) -> bool {
    match panel {
        Some(Panel::Terminal(_)) => matches!(
            state.peek(),
            Some((
                _,
                PeekStatus::Open {
                    has_open_prompt: true,
                    ..
                }
            ))
        ),
        Some(Panel::Session(panel)) => {
            let from_status = matches!(
                state.peek(),
                Some((
                    _,
                    PeekStatus::Open {
                        has_open_prompt: true,
                        ..
                    }
                ))
            );
            from_status || panel.stack.is_some_and(PromptStack::has_cards)
        }
        Some(Panel::External(panel)) => !panel.mapping.needs.is_empty(),
        _ => false,
    }
}

/// The header, banners, list, peek panel and the profiles that are not listed.
#[allow(clippy::too_many_arguments)]
fn draw_body(
    state: &FleetViewState,
    panel: Option<&Panel<'_>>,
    area: Rect,
    buf: &mut Buffer,
    theme: &FleetTheme,
    notice_row: u16,
    labels: &BTreeMap<RowKey, PrLabel>,
    views: Option<&ViewStyles>,
) {
    let width = usize::from(area.width);
    let mut y = area.y;
    if let Some(pass) = state.triage_header() {
        let progress = format!("Triage · {} of {} waiting", pass.position, pass.total);
        let room = width.saturating_sub(rows::columns_of(&progress) + pass.age.len() + 9);
        let profile = cut(&crate::history::sanitize(pass.profile), room / 2, false);
        let title = cut(
            &crate::history::sanitize(&pass.title),
            room.saturating_sub(rows::columns_of(&profile)),
            false,
        );
        let line = format!("{progress} · {title} · {profile} · {}", pass.age);
        draw_text(buf, area.x, y, &line, width, theme.header);
    } else {
        let header = header_text(state, width);
        draw_text(buf, area.x, y, &header.left, width, theme.header);
        if let Some((x, note)) = &header.note {
            let room = width.saturating_sub(usize::from(*x));
            draw_text(buf, area.x + *x, y, note, room, theme.dim);
        }
    }
    y += 1;
    if let Some(note) = state.scope_note() {
        draw_text(
            buf,
            area.x,
            y,
            &cut(note, width, false),
            width,
            theme.notice,
        );
        y += 1;
    }
    let unlisted = not_listed_lines(state.profiles());
    let total_body = usize::from(notice_row.saturating_sub(y));
    let panel_floor = panel.map_or(0, |panel| peek::approval_panel_floor(state, panel));
    // Reserve the rows an active approval card needs before spending rows on parked or unlisted
    // profile notices so fleet notices can never hide the choices or permanent warning.
    let reserved = unlisted.len().min(total_body.saturating_sub(panel_floor));
    let mut top = y;
    let mut avail = total_body.saturating_sub(reserved);

    let visible = state.visible();
    let columns = Columns::new(&visible, labels, area.width);
    let (lines, cursor_index) = body_lines(state, &visible, theme.keys.view_open.as_deref());
    let mut list_rows = match panel {
        None => avail,
        Some(_) if area.height >= SPLIT_HEIGHT => {
            avail - (avail / 2).max(MIN_PANEL_ROWS).max(panel_floor).min(avail)
        }
        Some(_) => 0,
    };
    if !visible.is_empty() && list_rows >= 3 {
        draw_text(buf, area.x, top, &columns.headings(), width, theme.dim);
        top += 1;
        avail -= 1;
        list_rows -= 1;
    }
    let shown = lines.len().min(list_rows);
    // The window starts at the smallest offset that keeps the cursor row in sight.
    let offset = match cursor_index {
        Some(index) => index.saturating_add(1).saturating_sub(list_rows),
        None => 0,
    };
    let cursor = state.cursor();
    for (index, line) in lines.iter().skip(offset).take(shown).enumerate() {
        let row_y = top + u16::try_from(index).unwrap_or(0);
        draw_body_line(
            buf, area.x, row_y, line, &columns, cursor, state, labels, theme,
        );
    }
    let mut next = top + u16::try_from(shown).unwrap_or(0);

    if let Some(panel) = panel {
        let room = avail - shown;
        let used = peek::draw_panel(
            state, panel, area.x, next, area.width, room, buf, theme, views,
        );
        next += u16::try_from(used).unwrap_or(0);
    }
    for line in &unlisted {
        if next >= notice_row {
            break;
        }
        draw_text(
            buf,
            area.x,
            next,
            &cut(line, width, false),
            width,
            theme.dim,
        );
        next += 1;
    }
}

/// Whether all of the question in front is on the screen. A yes counts only then.
#[must_use]
pub fn is_question_whole(state: &FleetViewState, area: Rect) -> bool {
    area.width >= MIN_WIDTH
        && area.height >= MIN_HEIGHT
        && state
            .question()
            .is_some_and(|(_, text)| put_away::shows_whole(&text, area))
}

/// What stands below the list in place of the notice: a question, or a sentence about an end or an
/// archive.
fn foot(state: &FleetViewState, theme: &FleetTheme, area: Rect) -> Option<Foot> {
    match state.focus() {
        Focus::ConfirmStop => {
            let (_, text) = state.question()?;
            let yes = put_away::hints(&[(&theme.keys.stop, "stop it")]);
            let keys = format!("{yes} · any other key keeps it running");
            Some(Foot::question(&text, &keys, area))
        }
        Focus::PutAway | Focus::List => Foot::of(state.put_away(), &theme.keys.put_away, area),
        _ => None,
    }
}

/// The rows of a notice with a command that is longer than one row. The header, the footer and two
/// rows of the list stay.
fn command_rows(state: &FleetViewState, area: Rect) -> Vec<String> {
    let most = usize::from(area.height).saturating_sub(4);
    let mut rows = (state.command_notice())
        .filter(|_| *state.focus() == Focus::List)
        .map(|notice| notice.rows(usize::from(area.width), most))
        .unwrap_or_default();
    rows.truncate(most);
    rows
}

fn draw_notice(
    state: &FleetViewState,
    area: Rect,
    buf: &mut Buffer,
    theme: &FleetTheme,
    row: u16,
    views: Option<&ViewStyles>,
) {
    if theme.held_key_hint && state.focus() == &Focus::Answer {
        draw_text(
            buf,
            area.x,
            row,
            "If releases aren't reported, press a different key before using this one again.",
            usize::from(area.width),
            theme.dim.add_modifier(Modifier::DIM),
        );
        return;
    }
    let Some(notice) = state.notice() else {
        let keys = &theme.keys.put_away;
        let text = put_away::hints(&[(&keys.end, "end"), (&keys.archive, "archive")]);
        if can_be_put_away(state) {
            let hints = match views {
                Some(v) => crate::chrome::hints(v, &text, t::FLEET_SECONDARY, theme.footer),
                None => ratatui::text::Line::styled(text, theme.footer),
            };
            buf.set_line(area.x, row, &hints, area.width);
        }
        return;
    };
    let width = usize::from(area.width);
    let clean = crate::history::sanitize(notice);
    if *state.focus() == Focus::Reply {
        // The end of the draft is where the person is typing, so the start gives way.
        let (text, used) = cut_tail(&clean, width.saturating_sub(1));
        draw_text(buf, area.x, row, &text, width, theme.notice);
        let caret = area.x + u16::try_from(used).unwrap_or(0);
        if caret < area.right() {
            let style = if views.is_some_and(ViewStyles::active) {
                theme.cursor
            } else {
                Style::new().reversed()
            };
            buf[(caret, row)].set_style(style);
        }
    } else {
        draw_text(
            buf,
            area.x,
            row,
            &cut(&clean, width, false),
            width,
            theme.notice,
        );
    }
}

/// Whether the cursor is on a session of Hermes, and nothing else is in front.
fn can_be_put_away(state: &FleetViewState) -> bool {
    *state.focus() == Focus::List
        && state.triage_request().is_none()
        && state.selected_run().is_none()
        && state
            .cursor()
            .and_then(|key| state.find_row(key))
            .is_some_and(|row| row.backend() == talaria_core::fleet::FleetBackend::Hermes)
}

fn footer_text(
    state: &FleetViewState,
    theme: &FleetTheme,
    has_card: bool,
    panel: Option<&Panel<'_>>,
) -> String {
    if state.triage_request().is_some() && matches!(state.focus(), Focus::List | Focus::Answer) {
        if state.parked_confirmation().is_some() {
            return "Esc cancel".to_owned();
        }
        let skip = theme
            .keys
            .skip
            .as_ref()
            .map_or_else(String::new, |key| format!(" · {key} skip"));
        let hint = match (state.focus(), panel) {
            (Focus::List, _) => Some("Waiting for request details".to_owned()),
            (_, Some(Panel::External(_))) => Some("Enter select · ↑↓ choose".to_owned()),
            (_, Some(Panel::Session(panel))) => {
                panel.stack.and_then(PromptStack::fleet_answer_hint)
            }
            _ => None,
        };
        return format!(
            "{BACK_TO_LIST}{skip}{}",
            hint.map_or_else(String::new, |s| format!(" · {s}"))
        );
    }
    match state.focus() {
        Focus::Reply => reply_footer(state, &theme.keys),
        Focus::Filter => FOOTER_FILTER.to_owned(),
        Focus::Answer => {
            let hint = match panel {
                Some(Panel::External(_)) => Some("Enter select · ↑↓ choose".to_owned()),
                Some(Panel::Session(panel)) => panel.stack.and_then(PromptStack::fleet_answer_hint),
                _ => None,
            };
            hint.map_or_else(
                || BACK_TO_LIST.to_owned(),
                |hint| format!("{BACK_TO_LIST} · {hint}"),
            )
        }
        // The question has its keys below it.
        Focus::ConfirmStop | Focus::PutAway => String::new(),
        Focus::List => {
            let escape = if !state.filter_text().is_empty() {
                "clear filter"
            } else if state.peek().is_some() {
                "close peek"
            } else {
                "close"
            };
            if state.seen_snapshot() && state.cursor().is_none() && panel.is_none() {
                let escape = format!("esc {escape}");
                return theme
                    .keys
                    .filter
                    .as_ref()
                    .map_or_else(|| escape.clone(), |key| format!("{key} filter · {escape}"));
            }
            let can_reply = state
                .cursor()
                .and_then(|key| state.find_row(key))
                .is_none_or(|row| {
                    row.backend() != talaria_core::fleet::FleetBackend::Acp
                        || !matches!(row.state, RowState::Working | RowState::NeedsYou)
                });
            list_footer(
                &theme.keys,
                state.selected_run().is_some(),
                has_card,
                can_reply,
                escape,
            )
        }
    }
}

/// Below the reply line: what became of the words, else its keys. While a turn runs a reply
/// waits for its end, and a second key hands the text to the turn itself.
fn reply_footer(state: &FleetViewState, keys: &FleetKeyLabels) -> String {
    if let Some(text) = state.reply_says() {
        return crate::history::sanitize(text).into_owned();
    }
    let mut parts = Vec::new();
    if state.waits_for_step() {
        parts.push("handed over".to_owned());
    }
    match keys.steer.as_ref().filter(|_| state.offers_steer()) {
        Some(steer) => parts.extend(["enter queue".to_owned(), format!("{steer} steer")]),
        None => parts.push("enter send".to_owned()),
    }
    parts.push("esc keep draft".to_owned());
    parts.join(" \u{b7} ")
}

fn list_footer(
    keys: &FleetKeyLabels,
    workflow: bool,
    has_card: bool,
    can_reply: bool,
    escape: &str,
) -> String {
    let mut parts = Vec::new();
    let mut hint = |key: &Option<String>, word: &str| {
        if let Some(key) = key {
            parts.push(format!("{key} {word}"));
        }
    };
    if workflow {
        hint(&keys.open, "open workflow");
    } else {
        hint(&keys.open, "open");
        hint(&keys.peek, "peek");
        if can_reply {
            hint(&keys.reply, "reply");
        }
        hint(&keys.stop, "stop");
        if has_card {
            hint(&keys.answer, "answer");
        }
        hint(&keys.review, "review");
    }
    hint(&keys.filter, "filter");
    hint(&Some("esc".to_owned()), escape);
    if !workflow {
        hint(&keys.open_in_pane, "new pane");
    }
    parts.join(" \u{b7} ")
}
