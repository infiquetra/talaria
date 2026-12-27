//! The members of the swarm one below the other, first the coordinator and the verifier: what each
//! does, what it runs on, how often it was asked and what it used.
use super::{
    super::workflow_block,
    Paint, draw_parts,
    facts::{Facts, Row as State, count, spend_line},
    list::{Window, pad, pad_left},
    needs_you,
    sections::{self, Text, holds, runs_on},
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Widget},
};
use std::ops::Range;
use talaria_workflow::progress::{
    AgentNode, format_money, format_tokens,
    swarm::{Piece, Standing},
    swarm_view::{Focus, Row, Spend, Team},
};
use unicode_width::UnicodeWidthStr;

/// The most cells for a name, a model and a number.
const NAME: usize = 16;
const MODEL: usize = 20;
const NUMBER: usize = 8;
const TURNS: usize = 5;
/// What the title of a piece keeps before a column that a member can do without is drawn.
const LEAST_ABOUT: usize = 24;

/// Where the rows are.
struct Table<'a> {
    team: Team<'a>,
    /// The names of the columns, where no row has to give way to them.
    heading: Option<Rect>,
    area: Rect,
    height: Height,
    window: Window,
}

impl<'a> Table<'a> {
    fn new(panel: Rect, facts: &Facts<'a>) -> Option<Self> {
        let state = facts.state;
        let team = state.swarm.team(&state.progress)?;
        let mut area = Block::bordered().inner(panel);
        // An open member does not change how the others look.
        let height = Height::fitting(members(&team.rows), area.height.into());
        let heading = (area.height > 3).then(|| {
            area = Rect::new(area.x, area.y + 1, area.width, area.height - 1);
            Rect::new(area.x, area.y - 1, area.width, 1)
        });
        let all = height.spans(&team.rows).last()?.end;
        let chosen = height.spans(&team.rows).nth(team.chosen)?;
        Some(Self {
            window: Window::new(all, &chosen, area.height.into()),
            team,
            heading,
            area,
            height,
        })
    }

    /// The rows that are on the screen, by their index, with their place there.
    fn shown(&self) -> impl Iterator<Item = (usize, Rect)> {
        let spans = self.height.spans(&self.team.rows).enumerate();
        spans.filter_map(|(index, span)| Some((index, self.window.place(&span, self.area)?)))
    }

    /// Which members are on the screen, when some are not.
    fn part(&self, paint: Paint<'_>) -> Option<Line<'static>> {
        let rows = &self.team.rows;
        let shown: Vec<_> = self.shown().map(|(index, _)| index).collect();
        let (first, last) = (*shown.first()?, *shown.last()?);
        if shown.len() == rows.len() {
            return None;
        }
        let hidden = rows[..first].iter().chain(&rows[last + 1..]);
        let asks = hidden.filter(|row| match row {
            Row::Member { piece, .. } => self.team.standings[*piece] == Standing::NeedsYou,
            _ => false,
        });
        let (from, to) = (members(&rows[..=first]), members(&rows[..=last]));
        let part = format!(" {from}–{to} of {} ", members(rows));
        Some(match asks.count() {
            0 => Line::styled(part, paint.theme.muted),
            asks => Line::styled(
                format!("{part}· {asks} {} ", needs_you(asks)),
                paint.theme.warning,
            ),
        })
    }
}

fn members(rows: &[Row<'_>]) -> usize {
    let is_member = |row: &&Row<'_>| !matches!(row, Row::Piece(_));
    rows.iter().filter(is_member).count()
}

/// How much of the screen a member takes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Height {
    Single,
    /// The model and the cost have a second row.
    Double,
    /// There is an empty row between two members as well.
    Loose,
}

impl Height {
    fn fitting(members: usize, room: usize) -> Self {
        match room / members.max(1) {
            0 | 1 => Self::Single,
            2 => Self::Double,
            _ => Self::Loose,
        }
    }

    /// The rows of the screen that each row of the team takes.
    fn spans(self, rows: &[Row<'_>]) -> impl Iterator<Item = Range<usize>> {
        rows.iter().scan(0, move |next, row| {
            let is_member = !matches!(row, Row::Piece(_));
            let gap = is_member && self == Self::Loose && *next > 0;
            let start = *next + usize::from(gap);
            *next = start + 1 + usize::from(is_member && self != Self::Single);
            Some(start..*next)
        })
    }
}

/// What the row under a terminal coordinate stands for, and whether it is the selected one.
pub(super) fn at(panel: Rect, facts: &Facts<'_>, position: Position) -> Option<(Focus, bool)> {
    let table = Table::new(panel, facts)?;
    let mut shown = table.shown();
    let (index, _) = shown.find(|(_, place)| place.contains(position))?;
    let focus = facts.state.swarm.focus_of_row(&table.team.rows[index])?;
    Some((focus, index == table.team.chosen))
}

pub(super) fn draw(panel: Rect, facts: &Facts<'_>, paint: Paint<'_>, buf: &mut Buffer) {
    let Some(table) = Table::new(panel, facts) else {
        return;
    };
    let mut block =
        workflow_block(" Team ", paint.theme, paint.styles).border_style(paint.theme.muted);
    if let Some(part) = table.part(paint) {
        block = block.title_bottom(part.right_aligned());
    }
    block.render(panel, buf);
    let rows = table.team.rows.iter();
    let rows: Vec<_> = rows
        .map(|row| Cells::new(row, &table.team, facts))
        .collect();
    let columns = Columns::new(&rows, table.area.width, table.height != Height::Single);
    if let Some(heading) = table.heading {
        columns.heading(heading, paint, buf);
    }
    for (index, place) in table.shown() {
        let is_chosen = index == table.team.chosen;
        columns.draw(place, &rows[index], is_chosen, paint, buf);
    }
}

/// What the inspector says about the selected member: how it stands, what it runs on, its pieces,
/// and who it worked with. Tells whether a member is selected, and not one of its pieces.
pub(super) fn inspect(facts: &Facts<'_>, text: &mut Text<'_>) -> bool {
    let state = facts.state;
    let Some(team) = state.swarm.team(&state.progress) else {
        return false;
    };
    let Row::Member { member, piece, .. } = &team.rows[team.chosen] else {
        return false;
    };
    let pieces = &facts.board.pieces;
    text.say(member.name, text.paint.heading());
    let row = State::of_piece(&facts.board.pieces[*piece], team.standings[*piece]);
    text.rows.push(Line::from(vec![
        Span::styled(row.line(), text.paint.tone(row.tone)),
        Span::styled(
            format!(" · {}", count(member.pieces.len(), "piece")),
            text.paint.theme.muted,
        ),
    ]));
    text.blank();
    text.field("On", &pieces[*piece].title);
    if let Some(agent) = facts.agent_of(member, *piece) {
        runs_on(agent, text);
    }
    let turns = state.swarm.count_turns(Some(member.name), &state.progress);
    text.field("Turns", &turns.to_string());
    let spend = state
        .swarm
        .spend_of_member(Some(member.name), &state.progress);
    text.parts("Spend     ", &spend_line(&spend), text.paint.theme.normal);
    holds(facts, text);

    text.section("Its pieces");
    for &at in &member.pieces {
        let row = State::of_piece(&pieces[at], team.standings[at]);
        let first = text.rows.len();
        text.hang(
            &format!("{} ", row.glyph),
            &pieces[at].title,
            text.paint.theme.normal,
        );
        text.rows[first].spans[0].style = text.paint.tone(row.tone);
    }
    let is_mine = |id: &String| {
        let at = facts.board.position(id);
        at.is_some_and(|at| member.pieces.contains(&at))
    };
    let mine = member.pieces.iter().flat_map(|&at| &pieces[at].needs);
    let got = mine.filter_map(|id| facts.board.piece(id));
    let gave = pieces
        .iter()
        .filter(|other| other.needs.iter().any(is_mine));
    let got = others(member.name, got);
    let gave = others(member.name, gave);
    text.blank();
    for (what, names) in [("Got results from", got), ("Gave results to", gave)] {
        if !names.is_empty() {
            text.plain(&format!("{what} {}.", names.join(", ")));
        }
    }
    true
}

/// Who has these pieces, each once, without `name`.
fn others<'a>(name: &str, pieces: impl Iterator<Item = &'a Piece>) -> Vec<&'a str> {
    let mut names = Vec::new();
    for piece in pieces {
        if piece.worker != name && !names.contains(&piece.worker.as_str()) {
            names.push(piece.worker.as_str());
        }
    }
    names
}

/// What a row says.
struct Cells {
    name: String,
    state: State,
    /// The piece it is on, or what the coordinator does.
    about: String,
    turns: usize,
    model: String,
    /// The second row, from the longest to the shortest that says something.
    more: Vec<String>,
    tokens: String,
    cost: String,
    is_piece: bool,
}

impl Cells {
    fn new(row: &Row<'_>, team: &Team<'_>, facts: &Facts<'_>) -> Self {
        let swarm = &facts.state.swarm;
        let progress = &facts.state.progress;
        let of_piece = |at: usize| {
            let piece = &facts.board.pieces[at];
            (
                State::of_piece(piece, team.standings[at]),
                piece.title.clone(),
            )
        };
        match row {
            Row::Coordinator => {
                let (state, about) = coordinator(facts);
                let turns = swarm.count_turns(None, progress);
                let agent = facts.agent(&Focus::Coordinator);
                Self {
                    name: "Coordinator".into(),
                    state,
                    about,
                    turns,
                    model: model(agent, facts),
                    more: more(&count(turns, "turn"), agent, facts),
                    ..Self::used(&swarm.spend_of_member(None, progress))
                }
            }
            Row::Verifier => {
                let turns = swarm.verifier_turns(progress).count();
                let agent = facts.agent(&Focus::Verifier);
                let about = match facts.board.verifier(facts.agents) {
                    Standing::Waiting => "Waits for finished work",
                    Standing::NeverStarted => "Judged nothing",
                    Standing::Done => "Judged the work",
                    _ => "Judges the work",
                };
                Self {
                    name: sections::VERIFIER.into(),
                    state: facts.row(&Focus::Verifier),
                    about: about.into(),
                    turns,
                    model: model(agent, facts),
                    more: more(&count(turns, "turn"), agent, facts),
                    ..Self::used(&facts.spend_of(&Focus::Verifier))
                }
            }
            Row::Member { member, piece, .. } => {
                let (state, about) = of_piece(*piece);
                let turns = swarm.count_turns(Some(member.name), progress);
                let agent = facts.agent_of(member, *piece);
                let had = format!(
                    "{}, {}",
                    count(member.pieces.len(), "piece"),
                    count(turns, "turn")
                );
                Self {
                    name: member.name.into(),
                    state,
                    about,
                    turns,
                    model: model(agent, facts),
                    more: more(&had, agent, facts),
                    ..Self::used(&swarm.spend_of_member(Some(member.name), progress))
                }
            }
            Row::Piece(at) => {
                let (state, about) = of_piece(*at);
                let piece = &facts.board.pieces[*at];
                let focus = Focus::Piece(piece.id.clone());
                let turns = piece.calls.len();
                Self {
                    name: format!("  round {}", piece.round),
                    state,
                    about,
                    turns,
                    model: model(facts.agent(&focus), facts),
                    is_piece: true,
                    ..Self::used(&facts.spend_of(&focus))
                }
            }
        }
    }

    /// The columns with numbers.
    fn used(spend: &Spend) -> Self {
        let has_none = spend.tokens == 0 && !spend.tokens_unknown;
        Self {
            tokens: match spend {
                _ if spend.tokens_unknown => "unknown".into(),
                // Someone is at work, and says it at the end of the turn.
                _ if has_none && spend.unreported => "–".into(),
                _ if spend.cache_unknown_turns > 0 => format!("≤{}", format_tokens(spend.tokens)),
                _ => format_tokens(spend.tokens),
            },
            cost: match spend.money {
                Some(_) if spend.unpriced > 0 => format!("≥{}", format_money(spend.money)),
                Some(_) => format_money(spend.money),
                None if has_none => String::new(),
                None => "no price".into(),
            },
            name: String::new(),
            state: State::of(Standing::Waiting),
            about: String::new(),
            turns: 0,
            model: String::new(),
            more: Vec::new(),
            is_piece: false,
        }
    }
}

/// What the coordinator does, in the words of someone who looks at it now.
fn coordinator(facts: &Facts<'_>) -> (State, String) {
    // The verifier has a row of its own.
    if facts.is_judged_now() && !facts.is_idle() {
        return (State::of(Standing::Waiting), "Waits for the verdict".into());
    }
    let state = facts.row(&Focus::Coordinator);
    let rounds = facts.board.rounds.len();
    let about = match facts.coordinator() {
        Standing::Done => "Gave the answer".into(),
        _ if facts.waits_for_you() => "Waits for your answer".into(),
        Standing::Failed | Standing::Stopped if facts.answer_so_far().is_some() => {
            "Answer unfinished".into()
        }
        Standing::Failed => "Found no answer".into(),
        Standing::Waiting if facts.waits_for_check() => "Waits for the check".into(),
        Standing::Waiting if !facts.plans_next() => "Waits for results".into(),
        Standing::Stopped | Standing::NeverStarted if rounds > 0 => {
            format!("Planned {}", count(rounds, "round"))
        }
        Standing::Stopped | Standing::NeverStarted => "Planned nothing".into(),
        _ => format!("Plans round {}", rounds + 1),
    };
    (state, about)
}

/// The model, where the row has a column for it.
fn model(agent: Option<&AgentNode>, facts: &Facts<'_>) -> String {
    let model = agent.map(|agent| agent.model.as_deref().unwrap_or("unknown"));
    model.unwrap_or_else(|| not_started(facts)).to_owned()
}

fn not_started(facts: &Facts<'_>) -> &'static str {
    if facts.is_idle() {
        "never started"
    } else {
        "not started"
    }
}

/// What a member had and what it runs on.
fn more(had: &str, agent: Option<&AgentNode>, facts: &Facts<'_>) -> Vec<String> {
    let Some(agent) = agent else {
        return vec![format!("{had} · {}", not_started(facts)), had.into()];
    };
    let model = agent.model.as_deref().unwrap_or("unknown model");
    let effort = agent.effort.as_deref().filter(|effort| !effort.is_empty());
    let effort = effort.map_or(String::new(), |effort| format!(" · {effort}"));
    let provider = agent.provider.as_deref();
    let on = provider.map_or(String::new(), |provider| format!(" on {provider}"));
    vec![
        format!("{had} · {model}{on}{effort}"),
        format!("{had} · {model}{effort}"),
        format!("{model}{effort}"),
        model.into(),
    ]
}

/// How wide each column is. The one for the piece takes what the others leave.
struct Columns {
    name: usize,
    state: usize,
    about: usize,
    has_turns: bool,
    model: Option<usize>,
    has_cost: bool,
    /// Somebody's work has a price.
    is_priced: bool,
    is_double: bool,
}

impl Columns {
    fn new(rows: &[Cells], width: u16, is_double: bool) -> Self {
        let widest = |cell: fn(&Cells) -> usize| rows.iter().map(cell).max().unwrap_or(0);
        let name = widest(|row| row.name.width()).min(NAME);
        let state = widest(|row| row.state.line().width());
        let is_priced = rows.iter().any(|row| row.cost.contains('$'));
        let taken = 2 + name + 2 + state + 2 + 1 + NUMBER + 1;
        let mut about = usize::from(width).saturating_sub(taken);
        // The second row of a member has these.
        let mut has_room = |column: usize| {
            let fits = !is_double && about >= LEAST_ABOUT + column;
            about -= if fits { column } else { 0 };
            fits
        };
        let has_turns = has_room(2 + TURNS);
        let model = widest(|row| row.model.width()).clamp("Model".len(), MODEL);
        let model = has_room(2 + model).then_some(model);
        let has_cost = is_priced && has_room(1 + NUMBER);
        Self {
            name,
            state,
            about,
            has_turns,
            model,
            has_cost,
            is_priced,
            is_double,
        }
    }

    fn heading(&self, area: Rect, paint: Paint<'_>, buf: &mut Buffer) {
        let mut text = format!(
            "  {}  {}  {}",
            pad("Member", self.name),
            pad("State", self.state),
            pad("Piece", self.about)
        );
        if let Some(model) = self.model {
            text.push_str(&format!("  {}", pad("Model", model)));
        }
        if self.has_turns {
            text.push_str(&format!("  {}", pad_left("Turns", TURNS)));
        }
        text.push_str(&format!(" {}", pad_left("Tokens", NUMBER)));
        if self.has_cost {
            text.push_str(&format!(" {}", pad_left("Cost", NUMBER)));
        }
        draw_parts(area, vec![Span::styled(text, paint.theme.muted)], buf);
    }

    fn draw(&self, area: Rect, row: &Cells, is_chosen: bool, paint: Paint<'_>, buf: &mut Buffer) {
        let (normal, muted) = (paint.theme.normal, paint.theme.muted);
        let tone = paint.tone(row.state.tone);
        let chosen = paint.focus().add_modifier(Modifier::BOLD);
        let or = |style: Style| if is_chosen { chosen } else { style };
        let name = match (row.is_piece, row.state.glyph) {
            // Who needs a person is found by the name too.
            (false, '●') => tone.add_modifier(Modifier::BOLD),
            (false, _) => normal,
            (true, _) => muted,
        };
        let mut parts = vec![
            Span::styled(if is_chosen { "> " } else { "  " }, chosen),
            Span::styled(pad(&row.name, self.name), or(name)),
            Span::styled(format!("  {}", pad(&row.state.line(), self.state)), tone),
            Span::styled(format!("  {}", pad(&row.about, self.about)), or(normal)),
        ];
        if let Some(model) = self.model {
            let model = format!("  {}", pad(&row.model, model));
            parts.push(Span::styled(model, muted));
        }
        if self.has_turns {
            let turns = pad_left(&row.turns.to_string(), TURNS);
            parts.push(Span::styled(format!("  {turns}"), muted));
        }
        parts.push(Span::styled(
            format!(" {}", pad_left(&row.tokens, NUMBER)),
            normal,
        ));
        if self.has_cost {
            let cost = pad_left(&row.cost, NUMBER);
            parts.push(Span::styled(format!(" {cost}"), muted));
        }
        draw_parts(area, parts, buf);
        if !self.is_double || area.height < 2 {
            return;
        }
        let area = Rect::new(area.x + 2, area.y + 1, area.width.saturating_sub(2), 1);
        let cost = match &row.cost {
            cost if self.is_priced => cost.as_str(),
            _ => "",
        };
        let room = usize::from(area.width).saturating_sub(2 + NUMBER + 1);
        let fits = row.more.iter().find(|more| more.width() <= room);
        let more = fits.or(row.more.last()).map_or("", String::as_str);
        let more = format!("{}  {}", pad(more, room), pad_left(cost, NUMBER));
        draw_parts(area, vec![Span::styled(more, muted)], buf);
    }
}
