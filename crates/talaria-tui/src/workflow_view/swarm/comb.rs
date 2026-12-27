//! The swarm as a honeycomb: the coordinator and the goal in the middle, and around it a cell for
//! each member with the piece it works on or did last, and one for the verifier once it has worked.
use super::{
    super::map::{Tone, run_mark},
    Paint, clean, draw_parts,
    facts::{Facts, Row, route},
    sections,
};
use crate::theme::surfaces::workflow_focus_title;
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Widget},
};
use talaria_core::comb::{
    Arrow, Claim, Comb, Edge, Member, Middle, Part, Shape, Share, Size, State, Tag,
};
use talaria_workflow::{
    progress::{
        RunState,
        live::ProgressKey,
        swarm::{Piece, Standing},
        swarm_view::{Focus, Move, Said},
    },
    swarm::SwarmOutcome,
};
use unicode_width::UnicodeWidthStr;

/// The smallest panel that shows a cell and what is beside it.
const LEAST: (u16, u16) = (20, 7);

/// The comb of the swarm on the screen, laid out in its panel.
struct Hive<'a> {
    comb: Comb,
    /// Where the comb is.
    area: Rect,
    /// The line under it, when that does not make the cells smaller.
    said: Option<Rect>,
    members: Vec<Seated<'a>>,
    /// How the verifier stands.
    verifier: Standing,
    /// Where every piece of the board is.
    standings: Vec<Standing>,
    /// The cell in focus.
    chosen: usize,
}

/// A member in its cell.
struct Seated<'a> {
    name: &'a str,
    /// Places on the board. Only the verifier has none.
    pieces: Vec<usize>,
    /// Which of them the cell shows.
    shown: usize,
}

impl Seated<'_> {
    fn piece(&self) -> Option<usize> {
        self.pieces.get(self.shown).copied()
    }
}

fn is_busy(standing: Standing) -> bool {
    standing.weight() >= Standing::Working.weight()
}

impl<'a> Hive<'a> {
    /// `None` when the panel is too small for a cell.
    fn new(panel: Rect, facts: &Facts<'a>) -> Option<Self> {
        if panel.width < LEAST.0 || panel.height < LEAST.1 {
            return None;
        }
        let standings = facts.board.standings(facts.agents);
        let focus = match facts.focus() {
            Focus::Piece(id) => facts.board.position(id),
            _ => None,
        };
        let mut chosen = 0;
        let mut members = Vec::new();
        for (seat, member) in facts.board.members().into_iter().enumerate() {
            let in_focus = member.pieces.iter().position(|&at| Some(at) == focus);
            if in_focus.is_some() {
                chosen = seat + 1;
            }
            members.push(Seated {
                name: member.name,
                shown: in_focus.unwrap_or_else(|| member.current(&standings)),
                pieces: member.pieces,
            });
        }

        // It has a cell from its first turn on, behind those who were there before it.
        let judged = facts.board.judged.first();
        if facts.has_judge_turns() {
            let seat = judged.map_or(members.len(), |judged| judged.members.min(members.len()));
            if *facts.focus() == Focus::Verifier {
                chosen = seat + 1;
            } else if chosen > seat {
                chosen += 1;
            }
            let verifier = Seated {
                name: sections::VERIFIER,
                pieces: Vec::new(),
                shown: 0,
            };
            members.insert(seat, verifier);
        }

        // Every agent that starts takes one of the swarm's turns, a new member's first one too.
        let is_open = facts.board.ended.is_none() && !facts.is_idle();
        let left = facts.most_turns().saturating_sub(facts.turns());
        let may_join = if is_open { left } else { 0 };
        let inner = Block::bordered().inner(panel);
        let size = |height| Size::fitting(members.len(), inner.width.into(), height);
        let (full, less) = (usize::from(inner.height), usize::from(inner.height) - 1);
        let has_room = size(less) == size(full) && size(less).height() <= less;
        let height = inner.height - u16::from(has_room);
        let area = Rect { height, ..inner };
        let before = facts.state.swarm.drawn.last();
        let count = members.len();
        Some(Self {
            comb: Comb::after(before, count, may_join, chosen, area.width, area.height),
            area,
            said: has_room.then(|| Rect::new(inner.x, area.bottom(), inner.width, 1)),
            members,
            verifier: facts.board.verifier(facts.agents),
            standings,
            chosen,
        })
    }

    fn member(&self, cell: usize) -> Option<&Seated<'a>> {
        self.members.get(cell.checked_sub(1)?)
    }

    fn standing(&self, member: &Seated<'_>) -> Standing {
        member
            .piece()
            .map_or(self.verifier, |at| self.standings[at])
    }

    fn has(&self, member: &Seated<'_>, standing: Standing) -> bool {
        let mut pieces = member.pieces.iter();
        pieces.any(|&at| self.standings[at] == standing)
            || (member.pieces.is_empty() && self.verifier == standing)
    }

    /// The colour of its state.
    fn tone(&self, member: &Seated<'_>, facts: &Facts<'_>) -> Tone {
        match member.piece() {
            Some(at) => Row::of(self.standings[at]).tone,
            None => facts.row(&Focus::Verifier).tone,
        }
    }

    /// What a cell stands for. In the middle that is the answer once there is one.
    fn focus(&self, cell: usize, facts: &Facts<'_>) -> Focus {
        if cell == self.chosen {
            return facts.focus().clone();
        }
        match self.member(cell) {
            Some(member) => member.piece().map_or(Focus::Verifier, |at| {
                Focus::Piece(facts.board.pieces[at].id.clone())
            }),
            None if facts.board.ended.is_some() => Focus::Goal,
            None => Focus::Coordinator,
        }
    }

    /// What happened with a member in the round on the screen.
    fn news(&self, member: &Seated<'_>, facts: &Facts<'_>) -> Option<Tag> {
        let (round, _) = facts.state.swarm.round();
        let mut reported = None;
        let judged = facts.board.judged.last();
        if member.pieces.is_empty() && judged.is_some_and(|judged| judged.round == round) {
            return Some(Tag::JustReported);
        }
        for &at in &member.pieces {
            let piece = &facts.board.pieces[at];
            match &piece.report {
                // Work that nobody will do any more is not new.
                None if piece.round == round && !facts.is_idle() => {
                    return Some(Tag::NewWork);
                }
                Some(report) if report.round == round && round > 0 => {
                    reported = Some(Tag::JustReported);
                }
                _ => {}
            }
        }
        reported
    }

    /// Why each cell should give the borders it shares its colour.
    fn claims(&self, facts: &Facts<'_>) -> Vec<Claim> {
        let cells = 0..self.members.len() + 7;
        cells.map(|cell| self.claim(cell, facts)).collect()
    }

    fn claim(&self, cell: usize, facts: &Facts<'_>) -> Claim {
        if cell == self.chosen {
            return Claim::Chosen;
        }
        let standing = match self.member(cell) {
            Some(member) if self.news(member, facts).is_some() => {
                return if self.has(member, Standing::NeedsYou) {
                    Claim::NeedsYou
                } else {
                    Claim::News
                };
            }
            Some(member) => self.standing(member),
            None if cell == 0 => facts.coordinator(),
            None => return Claim::Empty,
        };
        match standing {
            Standing::NeedsYou => Claim::NeedsYou,
            standing if is_busy(standing) => Claim::Working,
            _ => Claim::Done,
        }
    }

    /// The cell of the member that has a piece.
    fn cell_of(&self, piece: usize) -> Option<usize> {
        let has = |member: &Seated<'_>| member.pieces.contains(&piece);
        Some(self.members.iter().position(has)? + 1)
    }
}

/// The cell an arrow key goes to.
pub(super) fn beside(panel: Rect, facts: &Facts<'_>, key: &ProgressKey) -> Option<Focus> {
    let hive = Hive::new(panel, facts)?;
    let arrow = match key {
        ProgressKey::Up => Arrow::Up,
        ProgressKey::Down => Arrow::Down,
        ProgressKey::Left => Arrow::Left,
        _ => Arrow::Right,
    };
    let cell = hive.comb.toward(hive.chosen, arrow)?;
    Some(hive.focus(cell, facts))
}

/// How much of the swarm's work is done.
fn share(facts: &Facts<'_>) -> Share {
    Share {
        done: facts.tally.done,
        all: facts.tally.total,
    }
}

/// What the cell under a terminal coordinate stands for, and whether it is the one in focus.
pub(super) fn at(panel: Rect, facts: &Facts<'_>, position: Position) -> Option<(Focus, bool)> {
    let hive = Hive::new(panel, facts)?;
    if !hive.area.contains(position) {
        return None;
    }
    let (x, y) = (position.x - hive.area.x, position.y - hive.area.y);
    let claims = hive.claims(facts);
    let claim = |cell: usize| claims.get(cell).copied().unwrap_or(Claim::Empty);
    let cell = hive.comb.hit(x, y, share(facts), claim)?;
    Some((hive.focus(cell, facts), cell == hive.chosen))
}

/// Draw the comb. `moved` is how far the latest step is, from 0 to 1, while it moves.
pub(super) fn draw(
    panel: Rect,
    facts: &Facts<'_>,
    moved: Option<f64>,
    paint: Paint<'_>,
    buf: &mut Buffer,
) {
    let Some(hive) = Hive::new(panel, facts) else {
        super::put(panel, 0, "Too small for the swarm", paint.theme.muted, buf);
        return;
    };
    facts.state.swarm.drawn.keep(hive.comb.view());
    let mut block =
        super::workflow_block(" Swarm ", paint.theme, paint.styles).border_style(paint.theme.muted);
    if let Some((text, style)) = out_of_view(&hive, panel.width.saturating_sub(4), paint) {
        block = block.title_bottom(Line::styled(text, style).right_aligned());
    }
    block.render(panel, buf);
    let picture = Picture {
        hive: &hive,
        facts,
        paint,
        coordinator: facts.coordinator(),
    };
    for cell in hive.comb.drawn() {
        picture.fill(cell, buf);
    }
    picture.borders(buf);
    picture.middle(buf);
    for (seat, member) in hive.members.iter().enumerate() {
        picture.member(seat + 1, member, buf);
    }
    if let Some(moved) = moved {
        picture.moves(moved, buf);
    }
    if let Some(area) = hive.said {
        draw_said(area, facts, paint, buf);
    }
}

/// How many members have no room, and how many of those need a person.
fn out_of_view(hive: &Hive<'_>, room: u16, paint: Paint<'_>) -> Option<(String, Style)> {
    let hidden: Vec<_> = hive
        .comb
        .out_of_view()
        .filter_map(|cell| hive.member(cell))
        .collect();
    let asks = hidden
        .iter()
        .filter(|member| hive.has(member, Standing::NeedsYou))
        .count();
    let texts = match (hidden.len(), asks) {
        (0, _) => return None,
        (count, 0) => [
            format!(" {count} more out of view "),
            format!(" +{count} more "),
            format!(" +{count} "),
        ],
        (count, _) => [
            format!(
                " {count} more out of view · {asks} {} ",
                super::needs_you(asks)
            ),
            format!(" +{count} more · ●{asks} "),
            format!(" +{count} ●{asks} "),
        ],
    };
    let style = if asks > 0 {
        paint.theme.warning
    } else {
        paint.theme.muted
    };
    let texts = texts.into_iter();
    let mut fitting = texts.filter(|text| text.width() <= usize::from(room));
    Some((fitting.next()?, style))
}

struct Picture<'a, 'f> {
    hive: &'a Hive<'f>,
    facts: &'a Facts<'f>,
    paint: Paint<'a>,
    coordinator: Standing,
}

impl Picture<'_, '_> {
    /// What a member does for the piece in focus. A piece that ended without a result gave
    /// nothing, and its state says so.
    fn part_in_focus(&self, member: &Seated<'_>) -> Option<Tag> {
        let Focus::Piece(id) = self.facts.focus() else {
            return None;
        };
        let needs = &self.facts.board.piece(id)?.needs;
        let is_needed = |&&at: &&usize| needs.contains(&self.facts.board.pieces[at].id);
        let needed = member.pieces.iter().filter(is_needed);
        let standings: Vec<_> = needed.map(|&at| self.hive.standings[at]).collect();
        let is_open = |standing: &Standing| standing.weight() > 0;
        let has_result = |standing: &Standing| {
            use Standing::{CutShort, Done, Joined, NotJoined};
            matches!(standing, Done | Joined | NotJoined | CutShort)
        };
        if standings.iter().any(is_open) {
            // Nobody waits for work that nobody does.
            (!self.facts.is_idle()).then_some(Tag::WaitsForThis)
        } else {
            let gave = standings.iter().any(has_result);
            gave.then_some(Tag::GaveResult)
        }
    }

    /// The colour of a state behind the text of its cell, where the theme has one to give.
    fn fill(&self, cell: usize, buf: &mut Buffer) {
        let (tone, strength) = match self.hive.member(cell) {
            Some(member) => {
                let standing = self.hive.standing(member);
                let strength = if is_busy(standing) { 0.14 } else { 0.045 };
                (self.hive.tone(member, self.facts), strength)
            }
            None if cell == 0 => (Tone::Normal, 0.07),
            None => return,
        };
        let Some(tint) = self.paint.tint(tone, strength) else {
            return;
        };
        for line in self.hive.comb.lines(cell) {
            let (x, y) = (self.hive.area.x + line.x, self.hive.area.y + line.y);
            buf.set_style(Rect::new(x, y, line.width, 1), Style::new().bg(tint));
        }
    }

    fn borders(&self, buf: &mut Buffer) {
        let hive = self.hive;
        let claims = hive.claims(self.facts);
        let styles = claims.iter().enumerate();
        let styles: Vec<_> = styles
            .map(|(cell, &claim)| self.edge(cell, claim))
            .collect();
        let done = self.paint.tone(Tone::Success).add_modifier(Modifier::BOLD);
        let claim = |cell: usize| claims.get(cell).copied().unwrap_or(Claim::Empty);
        for edge in hive.comb.edges(share(self.facts), claim) {
            let Edge { x, y, shape, .. } = edge;
            let symbol = self.paint.symbol(match shape {
                Shape::Rising => "╱",
                Shape::Falling => "╲",
                Shape::Low => "▁",
            });
            let style = if edge.done { done } else { styles[edge.owner] };
            buf[(hive.area.x + x, hive.area.y + y)]
                .set_symbol(symbol)
                .set_style(on_tint(style));
        }
    }

    /// How the border of a cell looks where that cell owns it.
    fn edge(&self, cell: usize, claim: Claim) -> Style {
        let paint = self.paint;
        let bold = |style: Style| style.add_modifier(Modifier::BOLD);
        let dim = || paint.theme.muted.add_modifier(Modifier::DIM);
        let member = self.hive.member(cell);
        match claim {
            Claim::Chosen if member.is_some_and(|member| self.hides_need(member)) => {
                bold(paint.tone(Tone::Warning))
            }
            Claim::Chosen => bold(paint.focus()),
            Claim::NeedsYou => bold(paint.tone(Tone::Warning)),
            Claim::News => match member.and_then(|member| self.hive.news(member, self.facts)) {
                Some(tag) => self.tag(tag),
                None => paint.theme.muted,
            },
            Claim::Working => paint.tone(Tone::Running),
            Claim::Done => match member {
                Some(member) => {
                    let tone = self.hive.tone(member, self.facts);
                    paint.faint(tone, 0.5).unwrap_or_else(dim)
                }
                None => paint.theme.muted,
            },
            Claim::Empty => paint.faint(Tone::Muted, 0.35).unwrap_or_else(dim),
        }
    }

    fn tag(&self, tag: Tag) -> Style {
        match tag {
            Tag::GaveResult | Tag::WaitsForThis => self.paint.reference(),
            Tag::NewWork => self.paint.new_work(),
            Tag::JustReported => self.paint.tone(Tone::Success),
        }
    }

    /// The cell shows an older piece of a member that needs a person for another.
    fn hides_need(&self, member: &Seated<'_>) -> bool {
        self.hive.standing(member) != Standing::NeedsYou
            && self.hive.has(member, Standing::NeedsYou)
    }

    fn middle(&self, buf: &mut Buffer) {
        let (facts, size) = (self.facts, self.hive.comb.size());
        let goal = facts.board.charter.as_ref().map_or("", |c| &c.goal);
        let row = middle_state(facts, self.coordinator);
        let middle = Middle {
            goal: &clean(start(goal, room(size)), u16::MAX),
            share: share(facts),
            state: row.as_ref().map(state),
            chosen: self.hive.chosen == 0,
        };
        let state = row.as_ref().map_or(Tone::Success, |row| row.tone);
        self.write(
            0,
            size.middle(&middle, str::width),
            |part| match part {
                Part::Name => self.name(0, true),
                Part::State | Part::Count => self.paint.tone(state),
                Part::Filled => self.paint.tone(Tone::Success),
                Part::Rest => self.paint.theme.muted,
                _ => self.paint.theme.normal,
            },
            buf,
        );
    }

    fn verifier(&self, cell: usize, member: &Seated<'_>, buf: &mut Buffer) {
        let (facts, hive, size) = (self.facts, self.hive, self.hive.comb.size());
        let row = facts.row(&Focus::Verifier);
        let agent = facts.agent(&Focus::Verifier).filter(|_| size.half >= 4);
        let route = agent.map(route).unwrap_or_default();
        let runs_on = |at: usize| clean(route.get(at).copied().unwrap_or(""), u16::MAX);
        let is_chosen = cell == hive.chosen;
        let tag = hive.news(member, facts);
        let shown = Member {
            name: member.name,
            title: "Judges the work",
            state: state(&row),
            model: &runs_on(0),
            effort: &runs_on(1),
            marks: &[],
            shown: 0,
            tag,
            chosen: is_chosen,
        };
        let is_loud = is_chosen || is_busy(hive.verifier);
        let theme = self.paint.theme;
        self.write(
            cell,
            size.member(&shown, str::width),
            |part| match part {
                Part::Name => self.name(cell, is_loud),
                Part::State => self.paint.tone(row.tone),
                Part::Title if is_loud => theme.normal,
                Part::Tag => tag.map_or(theme.muted, |tag| self.tag(tag)),
                _ => theme.muted,
            },
            buf,
        );
    }

    fn member(&self, cell: usize, member: &Seated<'_>, buf: &mut Buffer) {
        let Some(at) = member.piece() else {
            return self.verifier(cell, member, buf);
        };
        let (facts, hive, size) = (self.facts, self.hive, self.hive.comb.size());
        let piece = &facts.board.pieces[at];
        let standing = hive.standing(member);
        let mut row = Row::of_piece(piece, standing);
        if row.line().width() > size.line(size.half) {
            row = Row::short_of_piece(piece, standing);
        }
        let marks: Vec<_> = member
            .pieces
            .iter()
            .map(|&at| Row::of(hive.standings[at]))
            .collect();
        let glyphs: Vec<_> = marks.iter().map(|mark| mark.glyph).collect();
        let agent = facts.agent(&Focus::Piece(piece.id.clone()));
        let route = agent.filter(|_| size.half >= 4).map(route);
        let route = route.unwrap_or_default();
        let runs_on = |at: usize| clean(route.get(at).copied().unwrap_or(""), u16::MAX);
        let hides_need = self.hides_need(member);
        let name = clean(member.name, u16::MAX);
        let news = self.hive.news(member, self.facts);
        let is_chosen = cell == hive.chosen;
        let tag = self.part_in_focus(member).filter(|_| !is_chosen).or(news);
        let shown = Member {
            name: &if hides_need && size.half > 1 {
                format!("● {name}")
            } else {
                name
            },
            title: &clean(&piece.title, u16::MAX),
            state: State {
                // The lowest cells have no room for more than one mark.
                glyph: if hides_need && size.half <= 1 {
                    '●'
                } else if size.half <= 1 {
                    Row::mark_of_piece(piece, standing)
                } else {
                    row.glyph
                },
                words: &row.text,
            },
            model: &runs_on(0),
            effort: &runs_on(1),
            marks: &glyphs,
            shown: member.shown,
            tag,
            chosen: is_chosen,
        };
        let is_loud = is_chosen || is_busy(standing);
        let tone = if hides_need && size.half <= 1 {
            Tone::Warning
        } else {
            row.tone
        };
        let theme = self.paint.theme;
        self.write(
            cell,
            size.member(&shown, str::width),
            |part| match part {
                Part::Name => self.name(cell, is_loud),
                Part::State => self.paint.tone(tone),
                Part::Title if is_loud => theme.normal,
                Part::Mark(at) if at == member.shown => {
                    let tone = self.paint.tone(marks[at].tone);
                    tone.add_modifier(Modifier::BOLD)
                }
                Part::Mark(at) => self.paint.tone(marks[at].tone),
                Part::Tag => tag.map_or(theme.muted, |tag| self.tag(tag)),
                _ => theme.muted,
            },
            buf,
        );
    }

    fn name(&self, cell: usize, is_loud: bool) -> Style {
        let theme = self.paint.theme;
        if cell == self.hive.chosen {
            workflow_focus_title(theme.normal, theme.selected)
        } else if is_loud {
            self.paint.heading()
        } else {
            theme.muted.add_modifier(Modifier::BOLD)
        }
    }

    fn write(
        &self,
        cell: usize,
        texts: Vec<talaria_core::comb::Text>,
        style: impl Fn(Part) -> Style,
        buf: &mut Buffer,
    ) {
        let lines: Vec<_> = self.hive.comb.lines(cell).collect();
        for text in texts {
            let Some(line) = lines.get(text.line) else {
                continue;
            };
            let column = text.column as u16;
            let x = self.hive.area.x + line.x + column;
            let y = self.hive.area.y + line.y;
            let room = usize::from(line.width.saturating_sub(column));
            let mut style = style(text.part);
            if !style.add_modifier.contains(Modifier::REVERSED) {
                style = on_tint(style);
            }
            buf.set_stringn(x, y, text.text, room, style);
        }
    }

    /// A dot for everything that moves, from the middle to a cell or back.
    fn moves(&self, moved: f64, buf: &mut Buffer) {
        let comb = &self.hive.comb;
        let moves = self.facts.state.swarm.moves();
        for one in moves.iter().flat_map(|moves| &moves.moves) {
            let (id, comes_back) = match one {
                Move::Work(id) => (id, false),
                Move::Result(id) => (id, true),
            };
            let cell = self.facts.board.position(id);
            let cell = cell.and_then(|piece| self.hive.cell_of(piece));
            let Some((middle, end)) = cell.and_then(|cell| comb.center(0).zip(comb.center(cell)))
            else {
                continue;
            };
            let (moved, tag) = if comes_back {
                (1.0 - moved, Tag::JustReported)
            } else {
                (moved, Tag::NewWork)
            };
            let on_the_way = |from: u16, to: u16| {
                let (from, to) = (f64::from(from), f64::from(to));
                (from + (to - from) * moved.clamp(0.0, 1.0)).round() as u16
            };
            let x = self.hive.area.x + on_the_way(middle.0, end.0);
            let y = self.hive.area.y + on_the_way(middle.1, end.1);
            buf[(x, y)]
                .set_symbol("•")
                .set_style(on_tint(self.tag(tag)).add_modifier(Modifier::BOLD));
        }
    }
}

/// Leaves the colour behind the text as it is.
fn on_tint(style: Style) -> Style {
    Style { bg: None, ..style }
}

fn state(row: &Row) -> State<'_> {
    State {
        glyph: row.glyph,
        words: &row.text,
    }
}

/// How the run and the coordinator stand, where that says more than how much is done.
fn middle_state(facts: &Facts<'_>, coordinator: Standing) -> Option<Row> {
    let state = facts.state;
    let ended = facts.board.ended.as_ref().map(|ended| ended.outcome);
    let run = state.progress.run.state;
    if !state.swarm.looks_back() {
        let (glyph, tone) = run_mark(run);
        match run {
            RunState::Running => {}
            RunState::Completed | RunState::CompletedWithFailures
                if ended == Some(SwarmOutcome::Done) =>
            {
                return Some(Row::new(glyph, "answered", tone));
            }
            RunState::Completed | RunState::CompletedWithFailures => {
                return Some(Row::new('!', facts.no_answer(), Tone::Warning));
            }
            over => return Some(Row::new(glyph, super::over_words(over), tone)),
        }
        if state.no_live_runner {
            return Some(Row::new('—', "runner stopped", Tone::Warning));
        }
    }
    if ended.is_some() {
        return Some(facts.row(&Focus::Goal));
    }
    let row = facts.row(&Focus::Coordinator);
    let tally = &facts.tally;
    let alone = tally.working + tally.queued + tally.needs_you == 0;
    match coordinator {
        Standing::NeedsYou | Standing::Stopped | Standing::Stopping => Some(row),
        _ if !state.swarm.looks_back() && state.run_suffix.is_some() => {
            let suffix = state.run_suffix.as_deref().unwrap_or_default();
            Some(Row::new('◌', suffix, Tone::Warning))
        }
        standing if is_busy(standing) && alone => Some(row),
        _ if tally.total == 0 => Some(row),
        _ => None,
    }
}

/// More characters than a cell has room for.
fn room(size: Size) -> usize {
    (0..2 * size.half).map(|line| size.line(line) + 1).sum()
}

/// The start of a text that may be long, cut anywhere behind what has room. A cut text is still
/// too long for its place, so it ends with an ellipsis there.
fn start(text: &str, room: usize) -> &str {
    // Some characters take no room.
    let end = text.char_indices().nth(4 * room + 16);
    end.map_or(text, |(end, _)| &text[..end])
}

/// What was said last: a result, or whom the coordinator gave new work.
fn draw_said(area: Rect, facts: &Facts<'_>, paint: Paint<'_>, buf: &mut Buffer) {
    let Some(said) = facts.state.swarm.said() else {
        return;
    };
    let room = usize::from(area.width);
    let (who, tone, text) = match said {
        Said::Result(piece) => {
            let row = Row::of(facts.board.standing(piece, None));
            let summary = piece.report.as_ref().map_or("", |report| &report.summary);
            let text = match summary.trim() {
                "" => format!("{} {}", piece.title, row.text),
                summary => start(summary, room).to_owned(),
            };
            (piece.worker.as_str(), paint.tone(row.tone), text)
        }
        Said::NewWork(pieces) => ("Coordinator", paint.new_work(), new_work(&pieces)),
        Said::End(ended) => {
            let (who, tone, text) = match ended.outcome {
                SwarmOutcome::Done => ("The goal has the answer", Tone::Success, &ended.answer),
                SwarmOutcome::Stuck => ("Coordinator", Tone::Warning, &ended.reason),
            };
            (who, paint.tone(tone), start(text, room).to_owned())
        }
    };
    let parts = vec![
        Span::styled(who, tone.add_modifier(Modifier::BOLD)),
        Span::raw("  "),
        Span::styled(text, paint.theme.normal),
    ];
    draw_parts(area, parts, buf);
}

fn new_work(pieces: &[&Piece]) -> String {
    let mut workers: Vec<&str> = Vec::new();
    for piece in pieces {
        if !workers.contains(&piece.worker.as_str()) {
            workers.push(&piece.worker);
        }
    }
    let count = match pieces.len() {
        1 => "1 new piece".to_owned(),
        count => format!("{count} new pieces"),
    };
    format!("{count} for {}", workers.join(", "))
}
