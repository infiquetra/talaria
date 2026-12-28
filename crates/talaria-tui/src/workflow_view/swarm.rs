//! The screen of a run with a swarm: how far it is, its members as a honeycomb, the map of its
//! pieces, and a page for each.
mod board;
mod cards;
mod comb;
mod facts;
mod inspector;
mod list;
mod motion;
mod page;
mod sections;
mod team;

pub use motion::Motions;

use super::{
    Keys, WorkflowTheme, clean,
    map::{Tone, run_mark},
    overview::run_elapsed,
    put, with_origin, workflow_block,
};
use crate::{
    keys::Action,
    theme::surfaces::{ViewStyles, mixed, stays_readable, tokens},
    work_map::split,
};
use facts::{Facts, Halt, Row, capital, money, partial_cache, tokens};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Widget},
};
use talaria_workflow::{
    progress::{
        RunState, format_tokens,
        live::{ProgressKey, ProgressState},
        swarm_view::{Focus, Only, Spot, SwarmKey, Tab, Waiting, Wrapped},
    },
    swarm::SwarmOutcome,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// The part of a name that still tells who it is.
const LEAST_NAME: usize = 8;

/// A list as wide as this has room for the inspector beside it.
const LEAST_LIST: u16 = 100;

/// How many rows Page Up and Page Down move a page.
const PAGE_ROWS: usize = 10;

/// Where the parts of the screen are.
struct Screen {
    header: Rect,
    tabs: Rect,
    plan: Rect,
    /// What the check of the joined work says. Only a swarm with checks has it.
    check: Rect,
    body: Rect,
    footer: Rect,
    /// Room for the three columns of the header.
    is_wide: bool,
}

impl Screen {
    fn new(area: Rect, state: &ProgressState) -> Self {
        let inner = Block::bordered().inner(area);
        let is_wide = inner.width >= 104 && inner.height >= 20;
        // A short screen keeps the map and drops what is around it. One that has no room for a map
        // still has a row for a notice.
        let (tabs, plan, footer) = match inner.height {
            0..8 => (0, 0, u16::from(has_notice(state))),
            8 => (0, 0, 0),
            9 => (0, 0, 1),
            10..13 => (1, 0, 1),
            13..16 => (1, 1, 2),
            _ => (1, 1, 3),
        };
        let has_checks = Facts::new(state).is_some_and(|facts| facts.checks().is_some());
        let check = u16::from(has_checks && inner.height >= 10);
        // The honeycomb needs every row there is.
        let is_tight = check > 0 && inner.height < 12 && state.swarm.tab() == Some(Tab::Swarm);
        let tabs = if is_tight { 0 } else { tabs };
        let mut y = inner.y;
        let mut take = |rows: u16| {
            let part = Rect::new(inner.x, y, inner.width, rows.min(inner.bottom() - y));
            y = part.bottom();
            part
        };
        let header = take(if is_wide { 3 } else { 1 });
        let tabs = take(tabs);
        let plan = take(plan);
        let check = take(check);
        let body = take(inner.bottom().saturating_sub(check.bottom() + footer));
        let footer = take(footer);
        Self {
            header,
            tabs,
            plan,
            check,
            body,
            footer,
            is_wide,
        }
    }

    /// Where the first notice goes, and where a second one does. Where the footer has no room, they
    /// cover the header or the last row of the body, so the map stays where it is.
    fn notices(&self) -> [Rect; 2] {
        let row = |area: Rect, y: u16| Rect::new(area.x, area.y + y, area.width, 1);
        let last = self.body.height.saturating_sub(1);
        match self.footer.height {
            0 => [self.header, row(self.body, last).intersection(self.body)],
            1 => [self.footer, self.header],
            _ => [row(self.footer, 0), row(self.footer, 1)],
        }
    }

    /// The map, and the inspector when both fit and it is not hidden.
    fn panels(&self, state: &ProgressState) -> (Rect, Option<Rect>) {
        let is_open = state.swarm.inspector && has_inspector(state, self.body.width);
        is_open
            .then(|| split(self.body, if self.is_wide { 31 } else { 28 }))
            .flatten()
            .map_or((self.body, None), |(map, inspector)| (map, Some(inspector)))
    }
}

/// The team or the board is on the screen, or behind a page.
fn is_list(state: &ProgressState) -> bool {
    matches!(state.swarm.tab(), Some(Tab::Team | Tab::Board))
}

/// Whether there is room for the inspector. The rows of a list need more beside it.
fn has_inspector(state: &ProgressState, width: u16) -> bool {
    let least = if is_list(state) { LEAST_LIST } else { 0 };
    width >= least && split(Rect::new(0, 0, width, 1), 0).is_some()
}

/// The key that opens a card shows the pieces of a member here.
fn opens_a_member(facts: &Facts<'_>) -> bool {
    let swarm = &facts.state.swarm;
    facts.tab == Tab::Team
        && swarm.page.is_none()
        && swarm.is_member_open(&facts.state.progress) == Some(false)
}

pub(super) fn render(
    area: Rect,
    keys: Keys<'_>,
    theme: &WorkflowTheme,
    styles: Option<&ViewStyles>,
    moved: Option<f64>,
    buf: &mut Buffer,
) {
    let state = keys.state;
    let screen = Screen::new(area, state);
    let mut title = "Swarm run".to_owned();
    // The wide header has the name of the run.
    if !screen.is_wide {
        title = format!("{title} · {}", state.progress.run.name);
    }
    let title = clean(&title, area.width.saturating_sub(4));
    let block = workflow_block(format!(" {title} "), theme, styles);
    with_origin(block, state, theme).render(area, buf);
    let Some(facts) = Facts::new(state) else {
        return;
    };
    let paint = Paint {
        theme,
        styles,
        wrapped: &state.swarm.wrapped,
    };
    // What a key could not do is said where the text for an agent leaves room.
    let first = state.footer.clone().filter(|_| state.steer_input.is_some());
    let notices = [
        first.or_else(|| asks(&facts, keys, screen.header.width)),
        said(keys, screen.header.width),
    ];
    let notices = || screen.notices().into_iter().zip(notices.iter().flatten());
    if screen.is_wide {
        draw_columns(screen.header, &facts, paint, buf);
    } else if notices().all(|(place, _)| place != screen.header) {
        draw_line(screen.header, &facts, paint, buf);
    }
    draw_tabs(screen.tabs, &facts, screen.is_wide, paint, buf);
    draw_plan(screen.plan, &facts, screen.is_wide, paint, buf);
    if let Some((check, command)) = facts.check() {
        let lead = if screen.is_wide {
            "Check        "
        } else {
            "Check  "
        };
        let mut parts = vec![
            Span::styled(lead, paint.theme.muted),
            Span::styled(check.line(), paint.tone(check.tone)),
        ];
        // Half of a command is no use to anybody.
        let command = format!(" · {}", command.lines().next().unwrap_or_default());
        let room = usize::from(screen.check.width).saturating_sub(taken(&parts));
        if command.width() > 3 && command.width() <= room {
            parts.push(Span::styled(command, paint.theme.muted));
        }
        draw_parts(screen.check, parts, buf);
    }
    let mut scrolls = false;
    if let Some(first) = state.swarm.page {
        scrolls = page::draw(screen.body, &facts, first, keys, paint, buf);
    } else {
        let (panel, inspector) = screen.panels(state);
        match facts.tab {
            Tab::Swarm => comb::draw(panel, &facts, moved, paint, buf),
            Tab::Map => cards::draw(panel, &facts, paint, buf),
            Tab::Team => team::draw(panel, &facts, paint, buf),
            Tab::Board => board::draw(panel, &facts, paint, buf),
            // The list that every run has is not drawn here.
            Tab::Agents => {}
        }
        if let Some(area) = inspector {
            inspector::draw(area, &facts, keys, paint, buf);
        }
    }
    let mut footer = screen.footer;
    for (place, notice) in notices().filter(|(place, _)| !place.is_empty()) {
        let row = " ".repeat(place.width.into());
        buf.set_string(place.x, place.y, row, paint.theme.normal);
        put(place, 0, notice, paint.theme.warning, buf);
        if footer.contains(place.as_position()) {
            footer = Rect::new(footer.x, footer.y + 1, footer.width, footer.height - 1);
        }
    }
    if footer.height > 0 {
        draw_footer(footer, &facts, keys, scrolls, paint, buf);
    }
}

/// Turn a key into what it does here. Where the next card is and how far a page scrolls depends
/// on what is drawn.
pub(super) fn route(state: &ProgressState, area: Rect, key: ProgressKey) -> ProgressKey {
    if state.confirmation_text().is_some() || state.is_typing() {
        return key;
    }
    let Some(facts) = Facts::new(state) else {
        return key;
    };
    let screen = Screen::new(area, state);
    let to = |key| ProgressKey::Swarm(key);
    let Some(first) = state.swarm.page else {
        return match key {
            ProgressKey::OpenAgent | ProgressKey::Details | ProgressKey::ViewReport(_) => {
                to(SwarmKey::Open)
            }
            // The rows of a list are in the same order however it is drawn.
            ProgressKey::Up | ProgressKey::Down | ProgressKey::Left | ProgressKey::Right
                if is_list(state) =>
            {
                key
            }
            ProgressKey::Up | ProgressKey::Down | ProgressKey::Left | ProgressKey::Right => {
                let panel = screen.panels(state).0;
                let next = if facts.tab == Tab::Swarm {
                    comb::beside(panel, &facts, &key)
                } else {
                    cards::beside(panel, &facts, &key)
                };
                next.map_or(key, |focus| to(SwarmKey::Focus(focus)))
            }
            // On the board they are its first line and its newest.
            _ if facts.tab == Tab::Board => key,
            ProgressKey::Swarm(SwarmKey::Home) => to(SwarmKey::Start),
            ProgressKey::Swarm(SwarmKey::End) => to(SwarmKey::Newest),
            _ => key,
        };
    };
    let last = page::last_line(screen.body, &facts);
    let first = first.min(last);
    to(SwarmKey::Scroll(match key {
        ProgressKey::Up => first.saturating_sub(1),
        ProgressKey::Down => (first + 1).min(last),
        ProgressKey::Swarm(SwarmKey::PageUp) => first.saturating_sub(PAGE_ROWS),
        ProgressKey::Swarm(SwarmKey::PageDown) => (first + PAGE_ROWS).min(last),
        ProgressKey::Swarm(SwarmKey::Home) => 0,
        ProgressKey::Swarm(SwarmKey::End) => last,
        ProgressKey::Left | ProgressKey::Right => {
            let focus = page::next(&facts, key == ProgressKey::Right);
            return to(SwarmKey::Focus(focus));
        }
        // The key that opened the page closes it, as the agent details do.
        ProgressKey::Details | ProgressKey::ViewReport(_) => return ProgressKey::CloseView,
        _ => return key,
    }))
}

/// Select what is under a terminal coordinate, or go to another tab. A second click on a cell of
/// the honeycomb or a row of a list opens it, and Enter opens everything.
pub(super) fn click(state: &ProgressState, area: Rect, position: Position) -> Option<ProgressKey> {
    let facts = Facts::new(state)?;
    let screen = Screen::new(area, state);
    if screen.tabs.contains(position) {
        let mut tabs = tabs(screen.tabs, &facts).into_iter();
        let (_, tab) = tabs.find(|(place, _)| place.contains(position))?;
        return if tab != facts.tab {
            Some(ProgressKey::Swarm(SwarmKey::Show(tab)))
        } else {
            state.swarm.page.map(|_| ProgressKey::CloseView)
        };
    }
    if state.swarm.page.is_some() {
        return None;
    }
    let panel = screen.panels(state).0;
    let (focus, is_open) = match facts.tab {
        Tab::Swarm => comb::at(panel, &facts, position)?,
        Tab::Map => (cards::at(panel, &facts, position)?, false),
        Tab::Team => team::at(panel, &facts, position)?,
        Tab::Board => return board::at(panel, &facts, position).map(ProgressKey::Swarm),
        Tab::Agents => return None,
    };
    Some(ProgressKey::Swarm(if is_open {
        SwarmKey::Open
    } else {
        SwarmKey::Focus(focus)
    }))
}

#[derive(Clone, Copy)]
struct Paint<'a> {
    theme: &'a WorkflowTheme,
    styles: Option<&'a ViewStyles>,
    wrapped: &'a Wrapped,
}

impl Paint<'_> {
    fn tone(self, tone: Tone) -> Style {
        tone.style(self.theme, self.styles)
    }

    fn heading(self) -> Style {
        self.theme.normal.add_modifier(Modifier::BOLD)
    }

    /// The colour of whatever is in focus.
    fn focus(self) -> Style {
        let fallback = self.theme.normal;
        self.styles.map_or(fallback, |view| {
            view.style(tokens::WORKFLOW_PLAN_FOCUSED, fallback)
                .remove_modifier(Modifier::REVERSED)
        })
    }

    fn new_work(self) -> Style {
        let fallback = self.theme.normal;
        self.styles.map_or(fallback, |view| {
            view.style(tokens::WORKFLOW_PLAN_ASSIGNMENT, fallback)
        })
    }

    /// What has to do with the piece in focus.
    fn reference(self) -> Style {
        let fallback = self.theme.normal;
        self.styles.map_or(fallback, |view| {
            view.style(tokens::WORKFLOW_PLAN_REFERENCE, fallback)
        })
    }

    /// The colour of a state at a part of its strength, for a line that should not stand out.
    fn faint(self, tone: Tone, part: f64) -> Option<Style> {
        let style = self.tone(tone);
        let ink = mixed(style.fg, style.bg, part)?;
        Some(style.fg(ink))
    }

    /// A hint of the colour of a state, to be put behind text that stays readable on it.
    fn tint(self, tone: Tone, part: f64) -> Option<Color> {
        let style = self.tone(tone);
        let surface = self.theme.normal.bg;
        let inks = [self.theme.normal, self.theme.muted, style];
        [1.0, 0.6, 0.3].iter().find_map(|less| {
            let tint = mixed(style.fg, surface, part * less)?;
            stays_readable(&inks, surface, tint).then_some(tint)
        })
    }

    fn symbol(self, glyph: &str) -> &str {
        self.styles.map_or(glyph, |view| view.border_symbol(glyph))
    }

    /// Something out of something, as a line that fills up.
    fn bar(self, area: Rect, part: u64, whole: u64, buf: &mut Buffer) {
        let length = u64::from(area.width);
        // A u128 because tokens and columns multiply; a bar over its end is a full one.
        let full = (u128::from(part) * u128::from(length))
            .checked_div(u128::from(whole))
            .map_or(0, |full| full.min(u128::from(length)) as usize);
        let line = Line::from(vec![
            Span::styled("━".repeat(full), self.tone(Tone::Success)),
            Span::styled("─".repeat(length as usize - full), self.theme.muted),
        ]);
        buf.set_line(area.x, area.y, &line, area.width);
    }
}

/// Draw `parts` one after another and return where they end. A part that does not fit is cut, and
/// the ones after it are left out.
fn draw_parts(area: Rect, parts: Vec<Span<'_>>, buf: &mut Buffer) -> u16 {
    let mut x = area.x;
    for part in parts {
        if area.height == 0 || x >= area.right() {
            break;
        }
        let text = clean(&part.content, area.right() - x);
        x = buf
            .set_stringn(x, area.y, &text, usize::from(area.right() - x), part.style)
            .0;
    }
    x
}

/// The state of a run that is over, in words that are short enough for a cell.
fn over_words(run: RunState) -> &'static str {
    match run {
        RunState::BudgetExhausted => "budget used up",
        run => run.as_str(),
    }
}

/// Where the swarm is, and how the run stands. The state of a run that is over comes first: it
/// may have failed after its swarm had the answer.
fn status(facts: &Facts<'_>, is_wide: bool) -> Row {
    use RunState::{Completed, CompletedWithFailures, Running};
    let state = facts.state;
    let run = &state.progress.run;
    let (round, _) = state.swarm.round();
    let ended = facts.board.ended.as_ref().map(|ended| ended.outcome);
    let mut place = match ended {
        Some(SwarmOutcome::Done) => "answered".to_owned(),
        Some(SwarmOutcome::Stuck) if run.state == Running => "stuck".to_owned(),
        Some(SwarmOutcome::Stuck) => format!("stuck in round {round}"),
        None if round == 0 => "start".to_owned(),
        None => format!("round {round}"),
    };
    let swarms = state.swarm.swarms();
    if swarms > 1 {
        place = format!("swarm {} of {swarms} · {place}", facts.board.number);
    }
    if state.swarm.looks_back() {
        let more = if is_wide && swarms == 1 {
            "looking back"
        } else {
            "past"
        };
        return Row::new('◂', format!("{} · {more}", capital(&place)), Tone::Muted);
    }
    let (glyph, tone) = run_mark(run.state);
    let answered = ended == Some(SwarmOutcome::Done);
    match run.state {
        Running => {}
        Completed if answered => return Row::new(glyph, "Finished", tone),
        CompletedWithFailures if answered => {
            return Row::new(glyph, capital(run.state.as_str()), tone);
        }
        over => {
            // It completed, but not with an answer.
            let (glyph, tone) = match over {
                Completed => ('!', Tone::Warning),
                _ => (glyph, tone),
            };
            let text = format!("{} · {place}", capital(over_words(over)));
            return Row::new(glyph, text, tone);
        }
    }
    let place = capital(&place);
    if state.no_live_runner {
        Row::new('—', format!("{place} · runner stopped"), Tone::Warning)
    } else if let Some(suffix) = &state.run_suffix {
        Row::new('◌', format!("{place} · {suffix}"), Tone::Warning)
    } else if ended.is_some() {
        Row::new(glyph, format!("{place} · the run goes on"), tone)
    } else {
        Row::new(glyph, place, tone)
    }
}

fn elapsed(facts: &Facts<'_>) -> Option<(&'static str, String)> {
    let state = facts.state;
    if state.swarm.looks_back() {
        return Some(("Elapsed", facts.since_start(facts.moment()?)?));
    }
    let label = if state.progress.run.state == RunState::Running {
        "Elapsed"
    } else {
        "Took"
    };
    Some((label, run_elapsed(state)?))
}

/// What `count` agents do that wait for a person.
fn needs_you(count: usize) -> &'static str {
    if count == 1 { "needs you" } else { "need you" }
}

/// How many pieces do what, each with its own colour: those who need a person first, and as many
/// others as there is room for. The end tells how many pieces the kinds have that are left out.
fn counts(facts: &Facts<'_>, room: usize, paint: Paint<'_>) -> Vec<Span<'static>> {
    let tally = facts.tally;
    let kinds = [
        (tally.needs_you, needs_you(tally.needs_you), Tone::Warning),
        (tally.working, "working", Tone::Running),
        (tally.failed, "failed", Tone::Failure),
        (tally.queued, "queued", Tone::Muted),
        (tally.waiting, "waiting", Tone::Muted),
        (tally.skipped, "skipped", Tone::Muted),
        (tally.stopped_by_you, "stopped by you", Tone::Muted),
        (tally.stopped, "stopped", Tone::Warning),
        (tally.never_started, "never started", Tone::Muted),
        (tally.cut_short, "cut short", Tone::Warning),
        (tally.not_joined, "not joined", Tone::Warning),
    ];
    let kinds: Vec<_> = kinds.into_iter().filter(|kind| kind.0 > 0).collect();
    let muted = paint.theme.muted;
    let mut parts = Vec::new();
    for shown in (1..=kinds.len()).rev() {
        parts.clear();
        for (count, label, tone) in &kinds[..shown] {
            if !parts.is_empty() {
                parts.push(Span::styled(" · ", muted));
            }
            parts.push(Span::styled(format!("{count} {label}"), paint.tone(*tone)));
        }
        if shown < kinds.len() {
            let more: usize = kinds[shown..].iter().map(|kind| kind.0).sum();
            let more = format!(" · {more} more");
            parts.push(Span::styled(more, muted));
        }
        if taken(&parts) <= room {
            return parts;
        }
    }
    parts.truncate(1);
    parts.retain(|part| part.content.width() <= room);
    parts
}

fn taken(parts: &[Span<'_>]) -> usize {
    parts.iter().map(|part| part.content.width()).sum()
}

/// What comes next when no piece is out or a person has to decide, in the words of someone who
/// looks at it now.
fn next_step(facts: &Facts<'_>) -> Option<&'static str> {
    use RunState::{Completed, CompletedWithFailures};
    let tally = facts.tally;
    if facts.waits_for_you() {
        return Some("it waits for your answer");
    }
    if tally.is_out() || tally.stopped + tally.never_started > 0 {
        return None;
    }
    let run = facts.state.progress.run.state;
    Some(
        match facts.board.ended.as_ref().map(|ended| ended.outcome) {
            Some(SwarmOutcome::Done) if matches!(run, Completed | CompletedWithFailures) => {
                "nothing left to do"
            }
            Some(SwarmOutcome::Done) => "the swarm has its answer",
            Some(SwarmOutcome::Stuck) if facts.answer_so_far().is_some() => {
                "the swarm ended, unfinished"
            }
            Some(SwarmOutcome::Stuck) => "the swarm ended without an answer",
            None if facts.is_idle() && tally.total == 0 => "none, the first round never ended",
            None if facts.is_idle() => "it stopped before the next round",
            None if tally.total == 0 => "none yet, the first round adds them",
            None if facts.is_judged_now() => "the verifier judges the work",
            None => "the coordinator plans what comes next",
        },
    )
}

fn draw_columns(area: Rect, facts: &Facts<'_>, paint: Paint<'_>, buf: &mut Buffer) {
    let share = |percent: u32| (u32::from(area.width) * percent / 100) as u16;
    let (left, middle) = (share(29), share(36));
    let column = |x: u16, width: u16| Rect::new(area.x + x + 1, area.y, width - 2, 3);
    let run = column(0, left);
    let pieces = column(left, middle);
    let usage = column(left + middle, area.width - left - middle);
    for divider in [run.right(), pieces.right()] {
        for y in area.y..area.bottom() {
            buf[(divider, y)]
                .set_symbol(paint.symbol("│"))
                .set_style(paint.theme.muted);
        }
    }
    let muted = paint.theme.muted;
    put(run, 0, &facts.state.progress.run.name, paint.heading(), buf);
    let now = status(facts, true);
    put(run, 1, &now.line(), paint.tone(now.tone), buf);
    if let Some((label, time)) = elapsed(facts) {
        put(run, 2, &format!("{label} {time}"), muted, buf);
    }

    let tally = facts.tally;
    let count = format!("Pieces  {}/{} done", tally.done, tally.total);
    put(pieces, 0, &count, paint.heading(), buf);
    let bar = Rect::new(pieces.x, pieces.y + 1, pieces.width.min(28), 1);
    paint.bar(bar, tally.done as u64, tally.total as u64, buf);
    let room = usize::from(pieces.width);
    let mut parts = counts(facts, room, paint);
    if let Some(next) = next_step(facts) {
        if parts.is_empty() {
            parts.push(Span::styled(next, muted));
        } else if taken(&parts) + 3 + next.width() <= room {
            parts.push(Span::styled(format!(" · {next}"), muted));
        }
    }
    let row = Rect::new(pieces.x, pieces.y + 2, pieces.width, 1);
    draw_parts(row, parts, buf);

    let spend = &facts.spend;
    let budget = facts.state.progress.run.token_budget;
    let mut used = format!("Tokens  {}", tokens(spend));
    if let Some(budget) = budget {
        used.push_str(&format!(" of {}", format_tokens(budget)));
        let bar = Rect::new(usage.x, usage.y + 1, usage.width.min(38), 1);
        paint.bar(bar, spend.tokens, budget, buf);
    }
    let cache = partial_cache(spend);
    if used.width() + cache.width() <= usize::from(usage.width) {
        used.push_str(cache);
    }
    put(usage, 0, &used, paint.heading(), buf);
    let cost = money(spend, facts.state.progress.run.money_budget);
    put(usage, 1 + u16::from(budget.is_some()), &cost, muted, buf);
}

/// The header in one row. The last counts give way to the tokens, then the time, and the tokens to
/// those who need a person.
fn draw_line(area: Rect, facts: &Facts<'_>, paint: Paint<'_>, buf: &mut Buffer) {
    let muted = paint.theme.muted;
    let mut usage = tokens(&facts.spend);
    if let Some(budget) = facts.state.progress.run.token_budget {
        usage.push_str(&format!("/{}", format_tokens(budget)));
    }
    let width = usage.width();

    let now = status(facts, false);
    let mut parts = vec![Span::styled(now.line(), paint.tone(now.tone))];
    let tally = facts.tally;
    let asks = match tally.needs_you {
        0 => 0,
        count => format!(" · {count} {}", needs_you(count)).width(),
    };
    let whole = usize::from(area.width);
    let mut room = whole;
    if tally.total > 0 {
        let count = format!("  {}/{} done", tally.done, tally.total);
        if taken(&parts) + count.width() + asks <= whole {
            parts.push(Span::styled(count, paint.heading()));
        }
    }
    if taken(&parts) + asks + 2 + width <= whole {
        room = whole - width - 2;
    }
    if let Some((_, time)) = elapsed(facts) {
        let time = Span::styled(format!(" · {time}"), muted);
        if taken(&parts) + time.content.width() + asks <= room {
            parts.insert(1, time);
        }
    }
    let counts = counts(facts, room.saturating_sub(taken(&parts) + 3), paint);
    if !counts.is_empty() {
        parts.push(Span::styled(" · ", muted));
        parts.extend(counts);
    }
    let end = usize::from(draw_parts(area, parts, buf) - area.x);
    if area.height > 0 && end + 2 + width <= whole {
        let width = width as u16;
        let area = Rect::new(area.right() - width, area.y, width, 1);
        put(area, 0, &usage, paint.theme.normal, buf);
    }
}

/// The tabs, each with the place of its name, the brackets of the open one included.
fn tabs(area: Rect, facts: &Facts<'_>) -> Vec<(Rect, Tab)> {
    let mut x = area.x;
    let tabs = facts.state.swarm.tabs(&facts.state.progress).into_iter();
    let places = tabs.map(|tab| {
        let gap = u16::from(tab == facts.tab);
        let place = Rect::new(x, area.y, tab.name().len() as u16 + 2, area.height);
        x = place.right();
        let name = Rect {
            x: place.x + 1 - gap,
            width: place.width - 2 + 2 * gap,
            ..place
        };
        (name.intersection(area), tab)
    });
    places.collect()
}

fn draw_tabs(area: Rect, facts: &Facts<'_>, is_wide: bool, paint: Paint<'_>, buf: &mut Buffer) {
    if area.height == 0 {
        return;
    }
    let chosen = |text: &str| Span::styled(format!("[{text}]"), paint.theme.selected);
    let muted = paint.theme.muted;
    let mut left = area.x;
    for (place, tab) in tabs(area, facts) {
        if tab == facts.tab {
            draw_parts(place, vec![chosen(tab.name())], buf);
        } else {
            put(place, 0, tab.name(), muted, buf);
        }
        left = place.right() + 2;
    }

    let (now, last) = facts.state.swarm.round();
    let is_closed = facts.state.swarm.is_closed();
    let name = |round: usize| match round {
        _ if round == last && is_closed => "End".to_owned(),
        0 if is_wide => "Start".to_owned(),
        _ => round.to_string(),
    };
    let back = now > 0 || facts.board.number > 1;
    let forward = facts.state.swarm.looks_back();
    // Round, the arrows and the rounds around this one, as many as there is room for.
    let room = usize::from(area.right().saturating_sub(left));
    let used = |from: usize, to: usize| {
        let names: usize = (from..=to).map(|round| name(round).width() + 1).sum();
        let cut = usize::from(from > 0) * 2 + usize::from(to < last) * 2;
        "Round ◂ ".width() + names + 2 + cut + "▸".width()
    };
    if used(now, now) > room {
        return;
    }
    let (mut from, mut to) = (now, now);
    loop {
        if from > 0 && used(from - 1, to) <= room {
            from -= 1;
        } else if to < last && used(from, to + 1) <= room {
            to += 1;
        } else {
            break;
        }
    }
    let arrow = |glyph: &'static str, is_open: bool| {
        Span::styled(glyph, if is_open { paint.theme.normal } else { muted })
    };
    let mut parts = vec![Span::styled("Round ", muted), arrow("◂", back)];
    if from > 0 {
        parts.push(Span::styled(" …", muted));
    }
    for round in from..=to {
        parts.push(Span::styled(" ", muted));
        parts.push(if round == now {
            chosen(&name(round))
        } else {
            Span::styled(name(round), muted)
        });
    }
    if to < last {
        parts.push(Span::styled(" …", muted));
    }
    parts.extend([Span::styled(" ", muted), arrow("▸", forward)]);
    let width: usize = parts.iter().map(|part| part.content.width()).sum();
    let x = area.right() - width as u16;
    draw_parts(Rect::new(x, area.y, area.right() - x, 1), parts, buf);
}

/// What the coordinator said last.
fn draw_plan(area: Rect, facts: &Facts<'_>, is_wide: bool, paint: Paint<'_>, buf: &mut Buffer) {
    let (text, style) = match facts.board.rounds.last() {
        None => (facts.first_plan(), paint.theme.muted),
        Some(round) => match &round.refused {
            Some(reason) => (reason.as_str(), paint.theme.warning),
            None => (round.plan.as_str(), paint.theme.normal),
        },
    };
    let mut parts = Vec::new();
    if is_wide {
        parts.push(Span::styled("Coordinator  ", paint.theme.muted));
    }
    if facts
        .board
        .rounds
        .last()
        .is_some_and(|r| r.refused.is_some())
    {
        parts.push(Span::styled("Could not use its plan: ", style));
    }
    parts.push(Span::styled(text.to_owned(), style));
    draw_parts(area, parts, buf);
}

/// There is something that a person has to know before anything else.
fn has_notice(state: &ProgressState) -> bool {
    let asks = !state.swarm.asks(&state.progress).is_empty();
    let takes_keys = state.confirmation_text().is_some() || state.steer_input.is_some();
    asks || takes_keys || state.footer.is_some()
}

/// Who waits for a person, wherever the person looks, and the key that leads there. The title goes
/// first where the line is short, then a part of the name, and then the key.
fn asks(facts: &Facts<'_>, keys: Keys<'_>, width: u16) -> Option<String> {
    let view = &facts.state.swarm;
    let Waiting { count, here, next } = view.waiting(&facts.state.progress);
    let go = keys.of(&[Action::ProgressNextAttention]);
    let session = facts.has_session(facts.focus());
    let session = keys.fixed(&SwarmKey::Session).filter(|_| session);
    let mut ends = match (&here, &next, session, go) {
        (None, _, _, Some(go)) => vec![format!(" · {go} goes there")],
        (Some(_), Some(_), Some(session), Some(go)) => vec![
            format!(" · {session} opens its session, {go} goes to the next"),
            format!(" · {session} session, {go} next"),
        ],
        (Some(_), Some(_), None, Some(go)) => vec![format!(" · {go} goes to the next")],
        (Some(_), _, Some(session), _) => vec![format!(" · {session} opens its session")],
        _ => Vec::new(),
    };
    ends.push(String::new());
    let ask = here.or(next)?;
    let piece = match &ask.spot {
        Spot::Card(Focus::Piece(id)) => view.piece_now(id),
        _ => None,
    };
    let who = match (&ask.spot, piece) {
        (_, Some(piece)) => &piece.worker,
        (Spot::Card(Focus::Verifier), _) => "The verifier",
        (Spot::Card(_), _) => "The coordinator",
        (Spot::Agent(_), _) => &ask.agent.label,
    };
    let (before, after) = match count {
        1 => ("● ".to_owned(), " needs you"),
        _ => (format!("● {count} agents need you: "), ""),
    };
    let width = usize::from(width);
    let room = |end: &str| {
        let taken = before.width() + after.width() + end.width();
        width.saturating_sub(taken)
    };
    let cut = |text: &str, room: usize| clean(text, u16::try_from(room).unwrap_or(u16::MAX));
    let has_name = |end: &&String| room(end) >= who.width().min(LEAST_NAME);
    let (keys, bare) = ends.split_at(ends.len() - 1);
    let whole = keys.iter().find(|end| who.width() <= room(end));
    let end = whole.or(keys.last().filter(has_name)).unwrap_or(&bare[0]);
    if count > 1 && !has_name(&end) {
        let count = format!("● {count} need you");
        let mut lines = ends.iter().map(|end| format!("{count}{end}"));
        let line = lines.find(|line| line.width() <= width);
        return Some(line.unwrap_or(count));
    }
    let who = cut(who, room(end));
    let title = piece.map_or("", |piece| &piece.title);
    let left = room(end).saturating_sub(who.width() + " on “”".width());
    let title = match cut(title, left) {
        title if left < 6 || title.is_empty() => String::new(),
        title => format!(" on “{title}”"),
    };
    Some(format!("{before}{who}{after}{title}{end}"))
}

/// The question that has to be answered before another key counts.
fn question(keys: Keys<'_>, width: u16) -> Option<String> {
    let text = keys.state.confirmation_text()?;
    let piece = keys.state.asks_to_stop_piece();
    let stops = match (keys.state.asks_to_stop_run(), piece) {
        (true, _) => Action::StopRun,
        (_, Some(_)) => Action::StopAgent,
        _ => return Some(text.to_owned()),
    };
    let yes = [stops, Action::ProgressConfirm].map(|yes| keys.of(&[yes]));
    let yes = yes.into_iter().flatten().collect::<Vec<_>>().join(" or ");
    let no = keys.of(&[Action::CloseView]);
    let end = |cancels: &str| {
        let no = no.as_ref();
        no.map_or(String::new(), |no| format!(" · {no} {cancels}"))
    };
    let Some(piece) = piece else {
        return Some(format!("stop run? {yes} confirms{}", end("cancels")));
    };
    // The keys stay readable where the line is short.
    let ends = [
        format!("? Its work is kept · {yes} confirms{}", end("cancels")),
        format!("? {yes} stops it{}", end("cancels")),
        format!("? {yes}{}", end("cancels")),
    ];
    let lead = "Stop piece ";
    let room = |end: &String| usize::from(width).saturating_sub(lead.width() + end.width());
    let fits = ends.iter().find(|end| piece.width() <= room(end));
    let end = fits.unwrap_or(&ends[2]);
    let piece = clean(piece, u16::try_from(room(end)).unwrap_or(u16::MAX));
    Some(format!("{lead}{piece}{end}"))
}

/// What a person writes to an agent. The end of it is where they are.
fn writes(state: &ProgressState, width: u16) -> Option<String> {
    let input = clean(state.steer_input.as_deref()?, u16::MAX);
    let agent = state.progress.agent(state.selected_agent_key()?)?;
    let turn = agent.swarm.as_deref();
    let piece = turn.and_then(|turn| state.swarm.piece_now(turn.piece.as_deref()?));
    let who = match (turn, piece) {
        (_, Some(piece)) => &piece.worker,
        (Some(turn), None) if turn.judges() => "the verifier",
        (Some(_), None) => "the coordinator",
        (None, _) => &agent.label,
    };
    let lead = format!("To {}: ", clean(who, width / 3));
    let room = usize::from(width).saturating_sub(lead.width() + 1);
    if input.width() <= room {
        return Some(format!("{lead}{input}▏"));
    }
    let mut left = room.saturating_sub(1);
    let end = input.char_indices().rev().take_while(|(_, letter)| {
        let width = letter.width().unwrap_or(0);
        let fits = width <= left;
        left = left.saturating_sub(width);
        fits
    });
    let from = end.last().map_or(input.len(), |(at, _)| at);
    Some(format!("{lead}…{}▏", &input[from..]))
}

/// What the last key asks or did.
fn said(keys: Keys<'_>, width: u16) -> Option<String> {
    let asks = question(keys, width).or_else(|| writes(keys.state, width));
    asks.or_else(|| keys.state.footer.clone())
}

/// What else is wrong with the run, and whether that is urgent.
fn trouble(facts: &Facts<'_>, keys: Keys<'_>, width: u16) -> Option<(String, bool)> {
    let state = facts.state;
    if let Some(problem) = &state.swarm.problem {
        let way = "the list of agents still follows the run";
        return Some((format!("! {problem} · {way}"), true));
    }
    let stuck = state.swarm.end();
    let stuck = stuck.filter(|ended| ended.outcome == SwarmOutcome::Stuck);
    if let Some(Halt { short, resume, .. }) = facts.halt()
        && (state.no_live_runner || stuck.is_none())
    {
        // A part of a command is no use to anybody, and neither is one that may be the wrong one.
        let mut lines = Vec::new();
        if let [resume] = &resume[..] {
            lines.push(format!("{short} · {resume} continues it"));
            lines.push(format!("{short} · {resume}"));
        }
        lines.retain(|line| line.width() <= width.into());
        lines.push(format!(
            "{short} · the page of the goal says how it goes on"
        ));
        return Some((lines.swap_remove(0), true));
    }
    if let Some(ended) = stuck {
        return Some((format!("✗ {}", ended.reason), true));
    }
    if let Some(short) = state.short_of_models()
        && let Some(charter) = &facts.board.charter
    {
        let short = short.words(charter);
        let lines = match keys.of(&[Action::ProgressModel]) {
            Some(key) => [
                format!("{short} · {key} adds another"),
                format!("{short} · {key}"),
                format!("No open model · {key} adds one"),
            ],
            None => [
                format!("{short} · talaria workflow add-model adds another"),
                format!("{short} · talaria workflow add-model"),
                "No open model · talaria workflow add-model".to_owned(),
            ],
        };
        let line = lines.into_iter().find(|line| line.width() <= width.into());
        return line.map(|line| (line, true));
    }
    if let Some(low) = state.runs_low()
        && let Some(key) = keys.of(&[Action::ProgressRaise])
    {
        let lines = [
            format!("{low} · {key} raises the limits"),
            format!("{low} · {key}"),
        ];
        let line = lines.into_iter().find(|line| line.width() <= width.into());
        return line.map(|line| (line, true));
    }
    (!state.connected).then(|| ("Journal only · gateway disconnected".into(), false))
}

/// A key, what it does, and how soon it is left out where the row is too long: the highest first.
type Hint = (String, &'static str, u8);

/// What the keys do here, in two rows. A key that is not bound is left out.
fn hints(facts: &Facts<'_>, keys: Keys<'_>, scrolls: bool, width: u16) -> [Vec<Hint>; 2] {
    use Action::{
        CloseView, CycleFilter, OpenAgent, PauseRun, ProgressDetails, ProgressDown, ProgressLeft,
        ProgressModel, ProgressNote, ProgressRaise, ProgressRight, ProgressStep, ProgressUp,
        ProgressViewResult, Steer, StopAgent, StopRun,
    };
    let state = facts.state;
    let view = &state.swarm;
    let (round, last) = view.round();
    let bound = |actions: &[Action], label, rank| Some((keys.of(actions)?, label, rank));
    let fixed = |key, label, rank| Some((keys.fixed(&key)?.to_owned(), label, rank));
    // Several keys for one thing, such as the arrows.
    let each = |actions: &[Action], label| {
        let keys: Vec<_> = actions.iter().filter_map(|key| keys.of(&[*key])).collect();
        let is_short = keys.iter().all(|key| key.width() == 1);
        let keys = keys.join(if is_short { "" } else { "/" });
        (!keys.is_empty()).then_some((keys, label, 0))
    };
    if state.steer_input.is_some() {
        // These two are the same whatever a person bound.
        let send = [("Enter".into(), "Send", 0), ("Esc".into(), "Cancel", 0)];
        return [send.into(), Vec::new()];
    }
    let is_page = view.page.is_some();
    let is_team = !is_page && facts.tab == Tab::Team;
    let is_board = !is_page && facts.tab == Tab::Board;
    // The pieces of the selected member are shown below it.
    let is_open = is_team && view.is_member_open(&state.progress) == Some(true);
    let mut first = Vec::new();
    let mut second = Vec::new();
    if is_page {
        first.extend(scrolls.then(|| each(&[ProgressUp, ProgressDown], "Scroll")));
        first.push(each(&[ProgressLeft, ProgressRight], "Piece"));
    } else {
        let arrows = [ProgressUp, ProgressDown, ProgressLeft, ProgressRight];
        let is_list = is_team || is_board;
        first.push(each(&arrows[..if is_list { 2 } else { 4 }], "Move"));
        let opens = if opens_a_member(facts) {
            "Pieces"
        } else {
            "Open"
        };
        first.push(bound(&[OpenAgent, ProgressDetails], opens, 0));
    }
    if round > 0 || facts.board.number > 1 {
        first.push(fixed(SwarmKey::Back, "Back a round", 0));
    }
    if view.looks_back() {
        first.push(fixed(SwarmKey::Forward, "Next round", 0));
    }
    if facts.has_session(facts.focus()) {
        first.push(fixed(SwarmKey::Session, "Session", 1));
    }
    if facts.can_steer() {
        first.push(bound(&[Steer], "Steer", 2));
    }
    if let Some(what) = facts.can_stop() {
        first.push(bound(&[StopAgent], what, 2));
    }
    if facts.state.can_move() {
        first.push(bound(&[ProgressStep], "Step", 3));
    }
    // On the board there has to be room for what the filter does.
    let rank = u8::from(is_board);
    if state.progress.run.state == RunState::Running {
        second.push(bound(&[PauseRun], "Pause", rank));
        second.push(bound(&[StopRun], "Stop", rank));
        if facts.can_note() {
            second.push(bound(&[ProgressNote], "Note", rank));
            second.push(bound(&[ProgressRaise], "Limits", rank + 1));
            // Where it matters most, the line above names this key.
            second.push(bound(&[ProgressModel], "Model", 9));
        }
    } else {
        second.push(bound(&[ProgressViewResult], "Result", rank));
    }
    if is_board && view.line().is_some() {
        let next = match view.next_only() {
            Some(Only::Member(_)) => "Only this member",
            Some(Only::Piece(_)) => "Only this piece",
            Some(Only::Kind(_)) => "Only this kind",
            None => "All lines",
        };
        second.push(bound(&[CycleFilter], next, 0));
    }
    if !is_page && has_inspector(state, width) {
        let label = if view.inspector {
            "Hide inspector"
        } else {
            "Show inspector"
        };
        second.push(fixed(SwarmKey::Inspector, label, 3));
    }
    if facts.tab == Tab::Swarm || (is_page && facts.tab == Tab::Team) {
        let next = match (&view.focus, view.next_piece()) {
            (Focus::Piece(_), Some(_)) => Some("Next piece"),
            (Focus::Goal, _) => Some("Coordinator"),
            (Focus::Coordinator, _) => Some("Goal"),
            _ => None,
        };
        second.push(next.and_then(|label| fixed(SwarmKey::NextPiece, label, 2)));
        if last > 0 {
            second.push(fixed(SwarmKey::Replay, "Replay", 1));
        }
    } else if is_open {
        second.push(fixed(SwarmKey::Fold, "Fold", 2));
    } else if !is_page
        && facts.tab == Tab::Map
        && let Some(is_open) = view.fold_here()
    {
        let label = if is_open { "Fold" } else { "Unfold" };
        second.push(fixed(SwarmKey::Fold, label, 2));
    }
    if let Some(next) = view.next_tab(&state.progress) {
        second.push(fixed(SwarmKey::Tab, next.name(), 0));
    }
    let leave = match view.only() {
        _ if is_page => "Back",
        Some(_) if is_board => "All lines",
        _ if is_open => "Back",
        _ => "Close",
    };
    second.push(bound(&[CloseView], leave, 0));
    [first, second].map(|row| fitting(row.into_iter().flatten().collect(), width.into()))
}

/// The hints that fit in a row.
fn fitting(mut row: Vec<Hint>, room: usize) -> Vec<Hint> {
    let width = |row: &[Hint]| {
        let hints = row
            .iter()
            .map(|(key, label, _)| key.width() + 1 + label.width());
        hints.sum::<usize>() + 3 * row.len().saturating_sub(1)
    };
    while width(&row) > room
        && let Some(least) = row.iter().map(|hint| hint.2).max().filter(|rank| *rank > 0)
    {
        row.retain(|hint| hint.2 != least);
    }
    row
}

fn draw_footer(
    area: Rect,
    facts: &Facts<'_>,
    keys: Keys<'_>,
    scrolls: bool,
    paint: Paint<'_>,
    buf: &mut Buffer,
) {
    let muted = paint.theme.muted;
    let mut rows = Vec::new();
    if !has_notice(facts.state) {
        match trouble(facts, keys, area.width) {
            Some((text, is_urgent)) => {
                let style = if is_urgent {
                    paint.theme.warning
                } else {
                    muted
                };
                rows.push(vec![Span::styled(text, style)]);
            }
            None if area.height > 2 => rows.push(Vec::new()),
            None => {}
        }
    }
    if facts.state.swarm.replays() {
        rows.push(vec![
            Span::styled("Replay of the rounds", paint.theme.normal),
            Span::styled(" · any key stops it", muted),
        ]);
    } else {
        let is_comb = facts.tab == Tab::Swarm && facts.state.swarm.page.is_none();
        let mut mark = facts.mark().filter(|_| is_comb && area.height == 1);
        rows.extend(hints(facts, keys, scrolls, area.width).map(|hints| {
            let mut parts = Vec::new();
            // The smallest cells have only a mark, so the words of the selected one stand here.
            if let Some(mark) = mark.take() {
                parts.push(Span::styled(mark.text, paint.tone(mark.tone)));
            }
            for (key, label, _) in hints {
                if !parts.is_empty() {
                    parts.push(Span::styled(" · ", muted));
                }
                parts.push(Span::styled(key, paint.theme.normal));
                parts.push(Span::styled(format!(" {label}"), muted));
            }
            parts
        }));
    }
    for (y, parts) in (area.y..area.bottom()).zip(rows) {
        draw_parts(Rect::new(area.x, y, area.width, 1), parts, buf);
    }
}
